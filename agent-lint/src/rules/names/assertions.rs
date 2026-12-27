use std::collections::HashSet;
use std::sync::OnceLock;

const ASSERTION_WORDS: &[&str] = &["is", "are", "was", "were", "has", "have", "had", "can", "could", "should", "will", "would", "does", "did", "do", "must", "carries", "exists"];
const PLACE_OR_STATE_PREPOSITIONS: &[&str] = &[
    "in",
    "at",
    "on",
    "off",
    "between",
    "within",
    "inside",
    "outside",
    "above",
    "below",
    "over",
    "under",
    "beneath",
    "underneath",
    "beyond",
    "behind",
    "before",
    "after",
    "past",
    "near",
    "among",
    "across",
    "beside",
    "into",
    "onto",
    "amid",
    "amidst",
    "throughout",
];
const NON_SUBJECT_OPENERS: &[&str] = &["not", "non", "no", "pre", "post", "re", "un", "sub", "co", "de", "dis", "mis", "pseudo", "quasi", "semi"];
const FOUR_LETTER_PARTICIPLES: &[&str] = &["used", "died", "tied", "lied", "owed", "awed", "dyed", "eyed", "eked", "fled", "bled", "bred", "sped", "pled", "iced"];
const EED_PARTICIPLES: &[&str] = &["agreed", "decreed", "freed", "guaranteed", "disagreed", "refereed", "squeegeed"];
const PROGRESSIVE_PARTICIPLES: &[&str] = &["running", "pending", "missing", "waiting", "remaining", "existing"];
const WRITE_OR_ENCODE_VERBS: &[&str] =
    &["write", "encode", "serialize", "serialise", "format", "emit", "pack", "dump", "marshal", "push", "put", "append", "send", "print", "render", "visit", "stringify", "store"];
const DATA_VALUE_WORDS: &[&str] = &["value", "boolean", "bool", "input", "item", "entry", "scalar", "literal", "bit", "truth", "element", "atom", "operand", "datum"];
const MIN_VERB_LETTERS: usize = 4;

const NON_PARTICIPLE_ED_LIST: &str = "hundred sacred hatred kindred naked wicked rugged ragged jagged embed biped moped infrared unred shred beloved dogged legged winged crooked wretched";

const IRREGULAR_PARTICIPLE_LIST: &str = concat!(
    "begun bent bound broken brought built burnt caught chosen dealt done drawn driven eaten fallen felt found forgiven forgotten frozen ",
    "given gone gotten grown held hidden hit hung kept known laid lain leant leapt learnt lent lost made meant met paid proven read ridden ",
    "risen seen sent set shaken shown shrunk shut slept slid sold sought spent spilt spoken sprung stood stolen struck stuck ",
    "sunk swept sworn taken taught thought thrown told torn understood undone woken won worn woven written ",
    "ran fell came went became began broke chose drew drove flew forgot froze grew hid knew rose shook shrank spoke stole swore threw tore woke wore wrote"
);

const FINAL_VERB_LIST: &str = concat!(
    "agrees appears applies arrives belongs bubbles closes collapses collides compiles completes connects continues converges crashes decays ",
    "departs dies differs disagrees disconnects diverges drains ends escapes expands expires fails fires fits flips flows freezes grows ",
    "hangs happens holds intersects leaks listens lives matches matters mutates navigates occurs opens overflows overlaps parses passes ",
    "persists reconnects recurses remains repeats resolves responds returns rotates runs seems shrinks sleeps stalls starts stops submits ",
    "succeeds survives terminates throws triggers truncates underflows validates varies waits wakes works"
);

const MIDDLE_VERB_LIST: &str = concat!(
    "accepts acquires adds allows applies approves assumes attaches bears becomes begins belongs binds blocks borrows breaks builds calls ",
    "catches changes checks closes collides comes conflicts connects consumes contains controls converts copies corresponds covers creates ",
    "crosses declares defines deletes delivers denies depends differs disables displays drains drops emits enables encodes ends enforces ",
    "ensures equals exceeds excludes expects exports extends fails fetches finds finishes fires fits follows forbids forwards gains ",
    "generates gets gives goes governs grants guarantees handles hides hits holds implements imports includes inherits intersects invokes ",
    "joins keeps knows lacks leaves links lives loads locks loses makes maps matches measures meets mentions merges misses modifies mounts ",
    "moves needs notifies offers omits opens overlaps overrides owns parses passes permits points precedes prefers preserves prevents ",
    "produces proves provides reaches reads receives references refers refuses rejects relates releases relies remains removes renders ",
    "requires resolves retains returns revokes runs satisfies saves sends serves sets shadows shares shows sits skips spans spends splits ",
    "stands starts stays stores succeeds supports takes targets throws tracks transforms triggers updates uses validates verifies violates ",
    "wants wraps writes"
);

fn word_set(cell: &'static OnceLock<HashSet<&'static str>>, raw: &'static str) -> &'static HashSet<&'static str> {
    cell.get_or_init(|| raw.split_ascii_whitespace().collect())
}

fn non_participle_ed() -> &'static HashSet<&'static str> {
    static SET: OnceLock<HashSet<&'static str>> = OnceLock::new();
    word_set(&SET, NON_PARTICIPLE_ED_LIST)
}

fn irregular_participles() -> &'static HashSet<&'static str> {
    static SET: OnceLock<HashSet<&'static str>> = OnceLock::new();
    word_set(&SET, IRREGULAR_PARTICIPLE_LIST)
}

fn final_verbs() -> &'static HashSet<&'static str> {
    static SET: OnceLock<HashSet<&'static str>> = OnceLock::new();
    word_set(&SET, FINAL_VERB_LIST)
}

fn middle_verbs() -> &'static HashSet<&'static str> {
    static SET: OnceLock<HashSet<&'static str>> = OnceLock::new();
    word_set(&SET, MIDDLE_VERB_LIST)
}

fn is_third_person_verb(word: &str) -> bool {
    word.len() >= MIN_VERB_LETTERS && word.ends_with('s') && !word.ends_with("ss")
}

fn is_participle(word: &str) -> bool {
    if irregular_participles().contains(word) || PROGRESSIVE_PARTICIPLES.contains(&word) || FOUR_LETTER_PARTICIPLES.contains(&word) {
        return true;
    }
    if word.len() < 5 || !word.ends_with("ed") || non_participle_ed().contains(word) {
        return false;
    }
    !word.ends_with("eed") || EED_PARTICIPLES.contains(&word)
}

fn opens_with_place_or_state(words: &[String]) -> bool {
    let [first, second, rest @ ..] = words else {
        return false;
    };
    if PLACE_OR_STATE_PREPOSITIONS.contains(&first.as_str()) {
        return true;
    }
    !rest.is_empty() && matches!((first.as_str(), second.as_str()), ("out", "of") | ("up", "to") | ("ahead", "of"))
}

fn has_subject_before_predicate(words: &[String]) -> bool {
    if words.len() < 2 || NON_SUBJECT_OPENERS.contains(&words[0].as_str()) {
        return false;
    }
    let last_index = words.len() - 1;
    words[1..].iter().enumerate().any(|(offset, word)| {
        let index = offset + 1;
        let text = word.as_str();
        is_participle(text) || (index == last_index && final_verbs().contains(text)) || (index < last_index && middle_verbs().contains(text))
    })
}

pub fn asserts_words(words: &[String]) -> bool {
    words.first().is_some_and(|word| is_third_person_verb(word))
        || words.iter().any(|word| ASSERTION_WORDS.contains(&word.as_str()))
        || opens_with_place_or_state(words)
        || has_subject_before_predicate(words)
}

pub fn is_bool_data_param(function_words: &[String], param_words: &[String], bool_param_count: usize) -> bool {
    let is_writer_or_encoder = function_words.first().is_some_and(|word| WRITE_OR_ENCODE_VERBS.contains(&word.as_str()));
    if !is_writer_or_encoder {
        return false;
    }
    let is_data_name = param_words.last().is_some_and(|word| DATA_VALUE_WORDS.contains(&word.as_str()));
    let names_bool = function_words.iter().any(|word| matches!(word.as_str(), "bool" | "boolean"));
    is_data_name || (names_bool && bool_param_count == 1)
}
