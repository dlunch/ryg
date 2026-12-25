/// The number every `#RANDOM` yields, so that a file always gives the same chart. 1 is within the range of any `#RANDOM`.
const RANDOM_VALUE: u32 = 1;

/// A `#RANDOM` in effect and the state of the `#IF` block being read under it.
struct Random {
    value: u32,
    block: Block,
}

#[derive(Clone, Copy, PartialEq)]
enum Block {
    /// Not between `#IF` and `#ENDIF`.
    Outside,
    /// In the branch that matches the random value.
    Taken,
    /// No branch has matched yet.
    Unmatched,
    /// Past the branch that matched.
    Finished,
}

/// Resolves the control flow and returns the remaining commands without their leading `#`.
pub fn resolve(text: &str) -> Vec<&str> {
    let mut commands = Vec::new();
    let mut randoms: Vec<Random> = Vec::new();

    for command in text.split(['\r', '\n']).filter_map(|line| line.trim().strip_prefix('#')) {
        let (name, argument) = command.split_once(char::is_whitespace).unwrap_or((command, ""));
        let label = argument.trim().parse::<u32>().ok();

        match name.to_ascii_uppercase().as_str() {
            // `#RONDAM` and `#END IF` are misspellings found in published charts.
            "RANDOM" | "RONDAM" => open_random(&mut randoms, RANDOM_VALUE),
            "SETRANDOM" => open_random(&mut randoms, label.unwrap_or(RANDOM_VALUE)),
            "IF" => {
                if randoms.is_empty() {
                    open_random(&mut randoms, RANDOM_VALUE);
                }
                // Blocks of one `#RANDOM` do not nest, so this also closes a block that lacks its `#ENDIF`.
                if let Some(random) = randoms.last_mut() {
                    random.block = if label == Some(random.value) { Block::Taken } else { Block::Unmatched };
                }
            }
            branch @ ("ELSEIF" | "ELSE") => {
                if let Some(random) = randoms.last_mut() {
                    random.block = match random.block {
                        Block::Taken => Block::Finished,
                        Block::Unmatched if branch == "ELSE" || label == Some(random.value) => Block::Taken,
                        block => block,
                    };
                }
            }
            "ENDIF" | "END" => {
                // A nested `#RANDOM` that lacks its `#ENDRANDOM` ends with the block containing it.
                if randoms.len() > 1 && randoms.last().is_some_and(|random| random.block == Block::Outside) {
                    randoms.pop();
                }
                if let Some(random) = randoms.last_mut() {
                    random.block = Block::Outside;
                }
            }
            "ENDRANDOM" => {
                randoms.pop();
            }
            _ => {
                if randoms.iter().all(|random| matches!(random.block, Block::Outside | Block::Taken)) {
                    commands.push(command);
                }
            }
        }
    }

    commands
}

fn open_random(randoms: &mut Vec<Random>, value: u32) {
    // `#ENDRANDOM` is commonly omitted: outside of a block, a new `#RANDOM` replaces the previous one instead of nesting.
    randoms.pop_if(|random| random.block == Block::Outside);
    randoms.push(Random {
        value,
        block: Block::Outside,
    });
}
