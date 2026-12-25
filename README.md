# ryg

A falling-note rhythm game for the keyboard. It plays existing charts, as a desktop program or in a web browser.

**[Play it in the browser](https://ryg.dlun.ch)** with charts from your own disk.

![A song with its background animation beside the lanes](docs/playing.png)

| Song list | Pause | Web browser |
| --- | --- | --- |
| ![Song list ordered by difficulty](docs/song-list.png) | ![Menu of a paused song](docs/pause.png) | ![Song list on the web page](docs/web-page.png) |

## Charts

| Format | Chart file | Files needed next to it |
| --- | --- | --- |
| BMS | `.bms`, `.bme`, `.bml`, `.pms` | The sound files the chart names (`.wav`, `.ogg`, `.mp3`, `.flac`), and its pictures (`.bmp`, `.png`, `.jpg`) and videos (MPEG-1 or MPEG-2, `.mpg`) |
| O2Jam | `.ojn` | The `.ojm` of the song |
| VOS | `.vos` | None |
| DJMax Trilogy | `.pak` | The patches of the song (`<song>_0001.pak`, ...) |

A file can contain several charts, such as the difficulties of a song. No charts or samples come with the game.

## Desktop

On Linux, building needs the development files of ALSA and Fontconfig (`libasound2-dev` and `libfontconfig-dev` on Ubuntu).
The sound goes to the PulseAudio server, which PipeWire provides too (`pipewire-pulse`), or straight to ALSA where none is running.

```sh
cargo run --release -p ryg-cli -- ~/songs /mnt/more-songs   # choose from everything in these folders
cargo run --release -p ryg-cli -- song.bms                  # play this file at once
```

The list has a row for each song. It fills while the folders are searched, and can be used meanwhile. Files that cannot be read are left out
and named in the log. Titles are shown with the fonts of the system; characters that none of them has appear as boxes.

Each file is a song with all its charts. Only BMS files share a row, if they are in the same folder and have the same title apart from a
difficulty in brackets at its end.

| Option | |
| --- | --- |
| `--chart <index>` | With a single file: play another of its charts than the first. They are printed with their indices |
| `--autoplay` | Let the game play by itself |
| `--speed <multiplier>` | Scroll speed from 0.25 to 10, 1 by default |
| `--volume <0 to 1>` | Master volume, 1 by default |
| `--soundfont <file>` | SoundFont (`.sf2`) to play `.vos` with instead of the built-in one |

## Web browser

The web client is a static page and needs WebGL 2. The newest version is at <https://ryg.dlun.ch>. To build it, [trunk](https://trunkrs.dev) and the
`wasm32-unknown-unknown` target are needed.

```sh
cd crates/web
trunk serve --release   # build and serve it on http://127.0.0.1:8080
trunk build --release   # or write it to crates/web/dist, to be put on any web server
```

Add folders with songs, or drop them on the page; they are read from your disk and not uploaded. The list is the same as in
the desktop program. Folders add up until it is cleared, and those with the same name count as one. Chrome leaves symbolic links out of a picked folder.

## Keys

| Lanes | Keys |
| --- | --- |
| 4 | `D` `F` `J` `K` |
| 5 | `D` `F` `Space` `J` `K` |
| 6 | `S` `D` `F` `J` `K` `L` |
| 7 | `S` `D` `F` `Space` `J` `K` `L` |
| 8 | `A` `S` `D` `F` `Space` `J` `K` `L` |
| 9 | `A` `S` `D` `F` `Space` `J` `K` `L` `;` |
| 10 | `A` `S` `D` `F` `G` `H` `J` `K` `L` `;` |
| 12 | `A` `Z` `S` `X` `D` `C` `,` `L` `.` `;` `/` `'` |
| 16 | `A` `Z` `S` `X` `D` `C` `F` `V` `M` `K` `,` `L` `.` `;` `/` `'` |

These are positions on a US keyboard, whatever layout is in use.

| In the song list | |
| --- | --- |
| `Up` `Down` `PageUp` `PageDown` `Home` `End` | Move the selection |
| `Left` `Right` | Choose the difficulty |
| Letters, `Backspace` | Search for songs that have every word in the title or the artist |
| `F2` | Order by name or by difficulty |
| `Enter` | Play |
| `Esc` | Leave the search. Without one, quit the desktop program |

By difficulty, a song has the place of the level that is shown for it, so choosing another difficulty changes the order. Levels of `.bms`, `.ojn` and
`.vos` files have different scales and follow each other in this order, then come the songs without a level, which are those of DJMax Trilogy. On the
page there is a field for the search, in which `Left` and `Right` move in the text, and a control for the order.

While a song is loaded, its picture is shown if it has one, and `Esc` leaves it. The loading scene of a DJMax Trilogy song is shown in the desktop
program only. The background animation of a BMS or DJMax Trilogy song runs beside the lanes. A video of a BMS chart in another format than above is left
out. If a BMS chart has a picture for it, that takes its place for a moment when a note is missed or hit badly.

| During a song | |
| --- | --- |
| `Up` `Down` | Faster or slower scrolling, by 0.25 from 0.25 to 10 |
| `Right` `Left` | Louder or quieter, by 5% |
| `R` | Start the song over after a countdown, also from the pause and the result screen |
| `Esc` | Pause. `Up` `Down` `Enter` choose whether to resume, restart or quit, and `Esc` resumes. On the result screen, leave the song |

A resumed song goes on where it was paused. The notes come down to there once more during a countdown, in which keys do not count. A long note that was
held ends at the pause.

## Credits

The built-in SoundFont is [1mgm.sf2](https://musical-artifacts.com/artifacts/6620), copyright E-mu Systems, Inc., 1993, under the
[Creative Commons Attribution 3.0](https://creativecommons.org/licenses/by/3.0/) licence. It is included unchanged. The rest of ryg is under
the [MIT licence](LICENSE).
