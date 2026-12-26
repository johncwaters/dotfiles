const VAGUE_NAMES: &[&str] = &["data", "tmp", "temp", "info", "result", "res", "val", "obj"];
const ABBREVIATIONS: &[&str] = &["cnt", "idx", "btn", "msg", "err", "ctx", "cfg", "num", "arr", "fn", "cb", "req", "opts", "prev", "curr", "cur", "evt", "el", "elem", "tok", "impl", "mgr"];
const ASSERTION_WORDS: &[&str] = &["is", "are", "was", "were", "has", "have", "had", "can", "could", "should", "will", "would", "does", "did", "do", "must", "carries", "exists"];
const DURATION_WORDS: &[&str] = &["timeout", "delay", "duration", "interval", "ttl", "elapsed", "latency", "cooldown", "debounce"];
const UNIT_WORDS: &[&str] = &[
    "ms",
    "milliseconds",
    "millis",
    "msec",
    "msecs",
    "seconds",
    "secs",
    "sec",
    "minutes",
    "mins",
    "hours",
    "hrs",
    "days",
    "weeks",
    "months",
    "years",
    "microseconds",
    "micros",
    "ns",
    "nanoseconds",
    "nanos",
    "ticks",
    "frames",
];
const CODE_WORDS: &[&str] = &["error", "errno", "exit"];
const HTTP_STATUS_DIGITS: usize = 3;
const MIN_VERB_LETTERS: usize = 4;

fn words_of(name: &str) -> Vec<String> {
    let mut words = vec![String::new()];
    let mut previous = ' ';
    for letter in name.chars() {
        let is_separator = letter == '_' || letter == '$';
        let opens_a_word = letter.is_ascii_uppercase() && (previous.is_ascii_lowercase() || previous.is_ascii_digit());
        if is_separator || opens_a_word {
            words.push(String::new());
        }
        if let Some(word) = words.last_mut().filter(|_| !is_separator) {
            word.extend(letter.to_lowercase());
        }
        previous = letter;
    }
    words.retain(|word| !word.is_empty());
    words
}

fn is_third_person_verb(word: &str) -> bool {
    word.len() >= MIN_VERB_LETTERS && word.ends_with('s') && !word.ends_with("ss")
}

pub fn is_vague(name: &str) -> bool {
    VAGUE_NAMES.contains(&name) || words_of(name).iter().any(|word| ABBREVIATIONS.contains(&word.as_str()))
}

pub fn is_single_letter(name: &str) -> bool {
    name.len() == 1 && name != "_" && name != "$"
}

pub fn asserts(name: &str) -> bool {
    let words = words_of(name);
    words.first().is_some_and(|word| is_third_person_verb(word)) || words.iter().any(|word| ASSERTION_WORDS.contains(&word.as_str()))
}

fn is_a_numbered_code(name: &str) -> bool {
    let is_a_timeout_constant = name.ends_with("TIMEOUT") && !name.contains(|letter: char| letter.is_ascii_lowercase());
    let is_an_http_status = |word: &str| word.len() == HTTP_STATUS_DIGITS && word.bytes().all(|digit| digit.is_ascii_digit());
    is_a_timeout_constant && words_of(name).iter().any(|word| CODE_WORDS.contains(&word.as_str()) || is_an_http_status(word))
}

pub fn is_duration_without_a_unit(name: &str) -> bool {
    if is_a_numbered_code(name) || words_of(name).iter().any(|word| UNIT_WORDS.contains(&word.as_str())) {
        return false;
    }
    let lowered = name.to_ascii_lowercase();
    let before_the_word = DURATION_WORDS.iter().find_map(|word| lowered.strip_suffix(word));
    before_the_word.is_some_and(|before| before.is_empty() || before.ends_with(|letter: char| letter == '_' || letter.is_ascii_lowercase()))
}
