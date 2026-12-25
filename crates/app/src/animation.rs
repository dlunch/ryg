//! Draws animations. Their colors are blended as they are stored in image files, which a camera of bevy cannot do on WebGL2. So a render pass of its
//! own draws into an image, and a material shows that on the screen.

use std::{array, io::Cursor, sync::Arc};

use bevy::{
    asset::{RenderAssetUsages, embedded_asset, load_embedded_asset},
    core_pipeline::schedule::camera_driver,
    mesh::{VertexBufferLayout, VertexFormat},
    prelude::*,
    render::{
        Extract, RenderApp, RenderStartup,
        render_asset::RenderAssets,
        render_resource::{
            AddressMode, AsBindGroup, BindGroupEntries, BindGroupLayoutDescriptor, BindGroupLayoutEntries, BlendComponent, BlendFactor,
            BlendOperation, BlendState, BufferUsages, ColorTargetState, ColorWrites, FilterMode, FragmentState, LoadOp, Operations, PipelineCache,
            RawBufferVec, RenderPassColorAttachment, RenderPassDescriptor, RenderPipelineDescriptor, Sampler, SamplerBindingType, SamplerDescriptor,
            ShaderStages, SpecializedRenderPipeline, SpecializedRenderPipelines, StoreOp, TextureFormat, TextureSampleType, VertexState,
            VertexStepMode,
            binding_types::{sampler, texture_2d},
        },
        renderer::{RenderContext, RenderDevice, RenderGraph, RenderQueue},
        texture::GpuImage,
    },
    shader::ShaderRef,
    sprite_render::{Material2d, Material2dPlugin},
};
use image::{DynamicImage, ImageReader, ImageResult, Limits};
use ryg_animation::{Animation, Blend, Factor, Filter, ImageFile, MAX_IMAGE_SIZE, Quad};

/// Colors as in image files.
const FORMAT: TextureFormat = TextureFormat::Rgba8Unorm;

/// Position, texture coordinates and color.
type Vertex = [f32; 8];
const VERTEX_FORMATS: [VertexFormat; 3] = [VertexFormat::Float32x2, VertexFormat::Float32x2, VertexFormat::Float32x4];
/// Corners of the two triangles of a quad.
const TRIANGLES: [usize; 6] = [0, 1, 2, 0, 2, 3];

/// Decodes a bmp, jpg or png file. Detects the format from the contents, as the names of files are not reliable.
pub fn decode(data: &[u8]) -> ImageResult<DynamicImage> {
    let mut reader = ImageReader::new(Cursor::new(data)).with_guessed_format()?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_IMAGE_SIZE);
    limits.max_image_height = Some(MAX_IMAGE_SIZE);
    reader.limits(limits);

    reader.decode()
}

/// An animation whose pictures are ready to be drawn.
pub struct DecodedAnimation {
    animation: Arc<Animation>,
    /// `None` for those that cannot be decoded.
    images: Vec<Option<Image>>,
}

impl DecodedAnimation {
    /// Takes long.
    pub fn new(animation: Arc<Animation>) -> Self {
        let decode = |file: &ImageFile| {
            let image = decode(&file.contents).inspect_err(|error| warn!("a picture of an animation is left out: {error}"));
            let mut image = image.ok()?.into_rgba8();
            if file.is_black_transparent {
                for pixel in image.pixels_mut().filter(|pixel| pixel.0[..3] == [0; 3]) {
                    pixel.0[3] = 0;
                }
            }
            Some(Image::from_dynamic(image.into(), false, RenderAssetUsages::RENDER_WORLD))
        };
        let images = animation.images.iter().map(decode).collect();

        Self { animation, images }
    }

    pub fn add_to(self, images: &mut Assets<Image>) -> DrawableAnimation {
        DrawableAnimation {
            animation: self.animation,
            images: self.images.into_iter().map(|image| image.map(|image| images.add(image))).collect(),
        }
    }
}

/// An animation whose pictures are where they are drawn from.
#[derive(Clone)]
pub struct DrawableAnimation {
    animation: Arc<Animation>,
    images: Arc<[Option<Handle<Image>>]>,
}

impl DrawableAnimation {
    /// Shows the animation from `time` on, as large as fits into `area`.
    pub fn play(
        &self,
        time: f64,
        area: Vec2,
        images: &mut Assets<Image>,
        meshes: &mut Assets<Mesh>,
        materials: &mut Assets<AnimationMaterial>,
    ) -> impl Bundle + use<> {
        let stage = self.animation.stage;
        let mut target = Image::new_target_texture(stage.x as u32, stage.y as u32, FORMAT, None);
        target.asset_usage = RenderAssetUsages::RENDER_WORLD;
        let target = images.add(target);

        (
            Playback {
                time,
                is_cut_away: false,
                animation: self.clone(),
                target: target.clone(),
            },
            Mesh2d(meshes.add(Rectangle::from_size(stage * (area / stage).min_element()))),
            MeshMaterial2d(materials.add(AnimationMaterial { image: target })),
        )
    }
}

/// An animation on the screen. There is one at most.
#[derive(Component)]
pub struct Playback {
    /// In seconds.
    pub time: f64,
    pub is_cut_away: bool,
    animation: DrawableAnimation,
    target: Handle<Image>,
}

/// Shows an image of the format `FORMAT` with the colors that it stores.
#[derive(Asset, TypePath, AsBindGroup, Clone)]
pub struct AnimationMaterial {
    #[texture(0)]
    #[sampler(1)]
    image: Handle<Image>,
}

impl Material2d for AnimationMaterial {
    fn fragment_shader() -> ShaderRef {
        "embedded://ryg_app/animation_material.wesl".into()
    }
}

/// What the render pass draws in the current frame.
#[derive(Resource)]
struct Drawing {
    target: Option<AssetId<Image>>,
    quads: Vec<DrawnQuad>,
    /// Six for each quad.
    vertices: RawBufferVec<Vertex>,
}

struct DrawnQuad {
    image: AssetId<Image>,
    filter: Filter,
    blend: Blend,
}

#[derive(Resource)]
struct QuadPipeline {
    layout: BindGroupLayoutDescriptor,
    shader: Handle<Shader>,
    nearest: Sampler,
    linear: Sampler,
}

pub fn add_to(app: &mut App) {
    embedded_asset!(app, "quads.wesl");
    embedded_asset!(app, "animation_material.wesl");
    app.add_plugins(Material2dPlugin::<AnimationMaterial>::default());

    app.sub_app_mut(RenderApp)
        .insert_resource(Drawing {
            target: None,
            quads: Vec::new(),
            vertices: RawBufferVec::new(BufferUsages::VERTEX),
        })
        .init_resource::<SpecializedRenderPipelines<QuadPipeline>>()
        .add_systems(RenderStartup, create_pipeline)
        .add_systems(ExtractSchedule, extract)
        .add_systems(RenderGraph, draw.before(camera_driver));
}

fn create_pipeline(mut commands: Commands, assets: Res<AssetServer>, device: Res<RenderDevice>) {
    let sampler_of = |filter| {
        device.create_sampler(&SamplerDescriptor {
            address_mode_u: AddressMode::Repeat,
            address_mode_v: AddressMode::Repeat,
            mag_filter: filter,
            min_filter: filter,
            ..default()
        })
    };

    commands.insert_resource(QuadPipeline {
        layout: BindGroupLayoutDescriptor::new(
            "quad",
            &BindGroupLayoutEntries::sequential(
                ShaderStages::FRAGMENT,
                (
                    texture_2d(TextureSampleType::Float { filterable: true }),
                    sampler(SamplerBindingType::Filtering),
                ),
            ),
        ),
        shader: load_embedded_asset!(assets.as_ref(), "quads.wesl"),
        nearest: sampler_of(FilterMode::Nearest),
        linear: sampler_of(FilterMode::Linear),
    });
}

impl SpecializedRenderPipeline for QuadPipeline {
    type Key = Blend;

    fn specialize(&self, blend: Blend) -> RenderPipelineDescriptor {
        let factor = |factor| match factor {
            Factor::Zero => BlendFactor::Zero,
            Factor::One => BlendFactor::One,
            Factor::SourceColor => BlendFactor::Src,
            Factor::OneMinusSourceColor => BlendFactor::OneMinusSrc,
            Factor::SourceAlpha => BlendFactor::SrcAlpha,
            Factor::OneMinusSourceAlpha => BlendFactor::OneMinusSrcAlpha,
            Factor::ScreenColor => BlendFactor::Dst,
            Factor::OneMinusScreenColor => BlendFactor::OneMinusDst,
        };

        RenderPipelineDescriptor {
            label: Some("quads".into()),
            layout: vec![self.layout.clone()],
            vertex: VertexState {
                shader: self.shader.clone(),
                buffers: vec![VertexBufferLayout::from_vertex_formats(VertexStepMode::Vertex, VERTEX_FORMATS)],
                ..default()
            },
            fragment: Some(FragmentState {
                shader: self.shader.clone(),
                targets: vec![Some(ColorTargetState {
                    format: FORMAT,
                    blend: Some(BlendState {
                        color: BlendComponent {
                            src_factor: factor(blend.source),
                            dst_factor: factor(blend.screen),
                            operation: BlendOperation::Add,
                        },
                        alpha: BlendComponent::REPLACE,
                    }),
                    write_mask: ColorWrites::COLOR,
                })],
                ..default()
            }),
            ..default()
        }
    }
}

fn extract(playback: Extract<Option<Single<&Playback>>>, mut drawing: ResMut<Drawing>) {
    drawing.target = playback.as_ref().map(|playback| playback.target.id());
    drawing.quads.clear();
    drawing.vertices.clear();
    let Some(playback) = &*playback else { return };

    let DrawableAnimation { animation, images } = &playback.animation;
    let mut quads = if playback.is_cut_away {
        animation.cutaway_at(playback.time)
    } else {
        Vec::new()
    };
    if quads.is_empty() {
        quads = animation.quads_at(playback.time);
    }
    for quad in quads {
        let image = match quad.image {
            // White.
            None => AssetId::default(),
            Some(image) => match &images[image.0] {
                Some(image) => image.id(),
                None => continue,
            },
        };
        drawing.quads.push(DrawnQuad {
            image,
            filter: quad.filter,
            blend: quad.blend,
        });
        drawing.vertices.extend(vertices(&quad, animation.stage));
    }
}

fn vertices(quad: &Quad, stage: Vec2) -> [Vertex; TRIANGLES.len()] {
    TRIANGLES.map(|corner| {
        let corner = quad.corners[corner];
        let position = (corner.position / stage * 2.0 - 1.0) * Vec2::new(1.0, -1.0);
        let values = [position.x, position.y, corner.uv.x, corner.uv.y];
        array::from_fn(|index| if index < 4 { values[index] } else { quad.color[index - 4] })
    })
}

fn draw(
    mut drawing: ResMut<Drawing>,
    pipeline: Res<QuadPipeline>,
    mut pipelines: ResMut<SpecializedRenderPipelines<QuadPipeline>>,
    mut cache: ResMut<PipelineCache>,
    images: Res<RenderAssets<GpuImage>>,
    queue: Res<RenderQueue>,
    mut context: RenderContext,
) {
    let Some(target) = drawing.target.and_then(|target| images.get(target)) else {
        return;
    };
    let device = context.render_device().clone();
    drawing.vertices.write_buffer(&device, &queue);

    let mut quads = Vec::with_capacity(drawing.quads.len());
    for quad in &drawing.quads {
        let id = pipelines.specialize(&cache, &pipeline, quad.blend);
        // Otherwise the first quad with this blending would be missing until its pipeline is there.
        cache.block_on_render_pipeline(id);
        let sampler = match quad.filter {
            Filter::Nearest => &pipeline.nearest,
            Filter::Linear => &pipeline.linear,
        };
        let bind_group = images.get(quad.image).map(|image| {
            device.create_bind_group(
                None,
                &cache.get_bind_group_layout(&pipeline.layout),
                &BindGroupEntries::sequential((&image.texture_view, sampler)),
            )
        });
        quads.push((id, bind_group));
    }

    let mut pass = context.command_encoder().begin_render_pass(&RenderPassDescriptor {
        label: Some("animation"),
        color_attachments: &[Some(RenderPassColorAttachment {
            view: &target.texture_view,
            depth_slice: None,
            resolve_target: None,
            ops: Operations {
                load: LoadOp::Clear(LinearRgba::BLACK.into()),
                store: StoreOp::Store,
            },
        })],
        ..default()
    });
    let Some(vertices) = drawing.vertices.buffer() else { return };
    pass.set_vertex_buffer(0, *vertices.slice(..));
    for (first, (pipeline, bind_group)) in (0..).step_by(TRIANGLES.len()).zip(&quads) {
        if let (Some(pipeline), Some(bind_group)) = (cache.get_render_pipeline(*pipeline), bind_group) {
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, bind_group, &[]);
            pass.draw(first..first + TRIANGLES.len() as u32, 0..1);
        }
    }
}
