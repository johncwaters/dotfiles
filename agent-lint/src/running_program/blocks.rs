use std::collections::HashSet;

pub struct Block {
    pub name: String,
    pub words: HashSet<String>,
    pub is_running: bool,
}

pub fn words_of(code: &str) -> impl Iterator<Item = &str> {
    code.split(|letter: char| !letter.is_alphanumeric() && letter != '_').filter(|word| !word.is_empty())
}

impl Block {
    pub fn of(name: &str, code: &str, is_running: bool) -> Self {
        Self { name: name.to_owned(), words: words_of(code).map(str::to_owned).collect(), is_running }
    }
}

fn names_of_running(blocks: &[Block]) -> HashSet<&str> {
    let mut running: HashSet<&str> = blocks.iter().filter(|block| block.is_running).map(|block| block.name.as_str()).collect();
    for _ in blocks {
        let known_count = running.len();
        let leading_there: Vec<&str> = blocks.iter().filter(|block| block.words.iter().any(|word| running.contains(word.as_str()))).map(|block| block.name.as_str()).collect();
        running.extend(leading_there);
        if running.len() == known_count {
            break;
        }
    }
    running
}

pub fn is_one_running(blocks: &[Block], used_names: &HashSet<&str>) -> bool {
    !names_of_running(blocks).is_disjoint(used_names)
}
