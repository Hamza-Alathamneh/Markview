//! Markdown-aware English spell checking and safe auto-correct for Markview.
use flate2::read::GzDecoder;
use regex::Regex;
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::Path;
use std::sync::OnceLock;

const COMMON_TYPOS_RAW: &[(&str, &str)] = &[
    ("teh", "the"), ("hte", "the"), ("adn", "and"), ("nad", "and"), ("taht", "that"),
    ("tath", "that"), ("wiht", "with"), ("wtih", "with"), ("thier", "their"),
    ("waht", "what"), ("whta", "what"), ("wich", "which"), ("whcih", "which"),
    ("becuase", "because"), ("beacuse", "because"), ("becasue", "because"),
    ("recieve", "receive"), ("recieved", "received"), ("recieving", "receiving"),
    ("writting", "writing"), ("writen", "written"), ("seperate", "separate"),
    ("seperately", "separately"), ("definately", "definitely"), ("definitly", "definitely"),
    ("occured", "occurred"), ("occurence", "occurrence"), ("ocurred", "occurred"),
    ("langauge", "language"), ("freind", "friend"), ("untill", "until"),
    ("compatable", "compatible"), ("compatble", "compatible"), ("exmaple", "example"),
    ("docuemnt", "document"), ("documnt", "document"), ("fucntion", "function"),
    ("funtion", "function"), ("varibale", "variable"), ("retrun", "return"),
    ("improt", "import"), ("progam", "program"), ("progarm", "program"),
    ("preveiw", "preview"), ("markdwon", "markdown"), ("sucess", "success"),
    ("succesful", "successful"), ("adress", "address"), ("begining", "beginning"),
    ("beleive", "believe"), ("calender", "calendar"), ("comming", "coming"),
    ("completly", "completely"), ("concious", "conscious"), ("diffrent", "different"),
    ("enviroment", "environment"), ("existance", "existence"), ("foriegn", "foreign"),
    ("goverment", "government"), ("grammer", "grammar"), ("happend", "happened"),
    ("immediatly", "immediately"), ("independant", "independent"), ("knowlege", "knowledge"),
    ("libary", "library"), ("maintenence", "maintenance"), ("mispell", "misspell"),
    ("neccessary", "necessary"), ("necesary", "necessary"), ("noticable", "noticeable"),
    ("parrallel", "parallel"), ("persistant", "persistent"), ("posession", "possession"),
    ("prefered", "preferred"), ("priviledge", "privilege"), ("publically", "publicly"),
    ("realy", "really"), ("refered", "referred"), ("relavant", "relevant"),
    ("rember", "remember"), ("repitition", "repetition"), ("rythm", "rhythm"),
    ("schedual", "schedule"), ("similiar", "similar"), ("sincerly", "sincerely"),
    ("speach", "speech"), ("suprise", "surprise"), ("temperture", "temperature"),
    ("tommorow", "tomorrow"), ("tounge", "tongue"), ("truely", "truly"),
    ("unfortunatly", "unfortunately"), ("usefull", "useful"), ("vaccum", "vacuum"),
    ("wether", "whether"), ("alot", "a lot"), ("mesage", "message"), ("mesages", "messages"),
    ("tpying", "typing"), ("wrod", "word"), ("thign", "thing"), ("windwo", "window"),
    ("dont", "don't"), ("doesnt", "doesn't"), ("didnt", "didn't"), ("cant", "can't"),
    ("wont", "won't"), ("isnt", "isn't"), ("arent", "aren't"), ("wasnt", "wasn't"),
    ("werent", "weren't"), ("hasnt", "hasn't"), ("havent", "haven't"), ("hadnt", "hadn't"),
    ("couldnt", "couldn't"), ("wouldnt", "wouldn't"), ("shouldnt", "shouldn't"),
    ("im", "I'm"), ("ive", "I've"), ("youre", "you're"), ("theyre", "they're"),
    ("thats", "that's"), ("whats", "what's"), ("theres", "there's"), ("heres", "here's"),
    ("lets", "let's"), ("whos", "who's"), ("iam", "I am"),
    ("abotu", "about"), ("accomodate", "accommodate"), ("acheive", "achieve"),
    ("acress", "across"), ("agressive", "aggressive"), ("apparant", "apparent"),
    ("arguement", "argument"), ("assasination", "assassination"), ("basicly", "basically"),
    ("bussiness", "business"), ("catagory", "category"), ("cemetary", "cemetery"),
    ("collegue", "colleague"), ("commitee", "committee"), ("concensus", "consensus"),
    ("curiousity", "curiosity"), ("desparate", "desperate"), ("dilema", "dilemma"),
    ("disapear", "disappear"), ("disapoint", "disappoint"), ("embarass", "embarrass"),
    ("explaination", "explanation"), ("familar", "familiar"), ("finaly", "finally"),
    ("flourescent", "fluorescent"), ("foward", "forward"), ("gaurd", "guard"),
    ("glamourous", "glamorous"), ("greatful", "grateful"), ("guarentee", "guarantee"),
    ("harrass", "harass"), ("humourous", "humorous"), ("ignorence", "ignorance"),
    ("interupt", "interrupt"), ("irresistable", "irresistible"), ("jelousy", "jealousy"),
    ("liason", "liaison"), ("lollypop", "lollipop"), ("millenium", "millennium"),
    ("miniscule", "minuscule"), ("mischevious", "mischievous"), ("momento", "memento"),
    ("naturaly", "naturally"), ("nieghbor", "neighbor"), ("ocassion", "occasion"),
    ("oficial", "official"), ("oportunity", "opportunity"), ("orginal", "original"),
    ("outragous", "outrageous"), ("particulary", "particularly"), ("passtime", "pastime"),
    ("percieve", "perceive"), ("personel", "personnel"), ("pharoah", "pharaoh"),
    ("peice", "piece"), ("playwrite", "playwright"), ("politican", "politician"),
    ("potatos", "potatoes"), ("preceeding", "preceding"), ("presance", "presence"),
    ("probaly", "probably"), ("profesional", "professional"), ("promiss", "promise"),
    ("pronounciation", "pronunciation"), ("proove", "prove"), ("psycic", "psychic"),
    ("que", "queue"), ("queston", "question"), ("reccomend", "recommend"),
    ("rediculous", "ridiculous"), ("refering", "referring"), ("relevent", "relevant"),
    ("religous", "religious"), ("reminise", "reminisce"), ("resistence", "resistance"),
    ("sargent", "sergeant"), ("scedule", "schedule"), ("scissers", "scissors"),
    ("sence", "sense"), ("sentance", "sentence"), ("shoud", "should"),
    ("sieze", "seize"), ("sofware", "software"), ("somthing", "something"),
    ("studing", "studying"), ("subconcious", "subconscious"), ("supercede", "supersede"),
    ("surpress", "suppress"), ("tendancy", "tendency"), ("therefor", "therefore"),
    ("threshhold", "threshold"), ("tomatos", "tomatoes"), ("transfered", "transferred"),
    ("twelth", "twelfth"), ("tyrany", "tyranny"), ("underate", "underrate"),
    ("unecessary", "unnecessary"), ("upholstry", "upholstery"),
    ("usible", "usable"), ("visable", "visible"), ("warrantly", "warranty"),
    ("wednesday", "Wednesday"), ("wierd", "weird"), ("whereever", "wherever"),
    ("whitch", "which"), ("wihch", "which"), ("workng", "working"), ("yeild", "yield"),
];

const TECH_WHITELIST_RAW: &[&str] = &[
    "markview", "crossnote", "markdown", "mermaid", "graphviz", "katex", "mathjax",
    "wayland", "hyprland", "pyside", "shiboken", "fedora", "ubuntu", "debian", "arch",
    "linux", "macos", "windows", "github", "gitlab", "vscode", "nodejs", "npm", "nvm",
    "fnm", "volta", "scoop", "homebrew", "venv", "pip", "pipx", "setuptools", "pyproject",
    "localhost", "json", "yaml", "toml", "html", "css", "svg", "png", "jpg", "jpeg",
    "webp", "gif", "ico", "avif", "bmp", "pdf", "utf", "ascii", "bom", "crlf", "lf",
    "regex", "symlink", "symlinks", "stylesheet", "stylesheets", "webview", "webengine",
    "chromium", "webkit", "webkitgtk", "rust", "cargo", "rustc", "tauri", "wry", "tao",
    "frontend", "backend", "codebase", "filename", "filenames", "filepath",
    "tooltip", "tooltips", "checkbox", "checkboxes", "blockquote", "blockquotes",
    "callout", "callouts", "admonition", "admonitions", "autocomplete", "autocorrect",
    "spellcheck", "spellchecker", "reinstall", "uninstall", "powershell", "dotfiles",
    "repo", "repos", "config", "configs", "cli", "gui", "async", "todo", "todos",
    "subfolder", "subfolders", "subdirectory", "subdirectories", "screenshot", "screenshots",
    "previewer", "distro", "distros", "dropdown", "scrollbar", "scrollbars", "toolbar",
    "sidebar", "metadata", "frontmatter", "url", "urls", "uri", "uris", "api", "apis",
    "sdk", "ide", "dom", "csp", "wasm", "tex", "tikz", "latex", "pandoc", "plantuml",
    "wavedrom", "vega", "qt", "xdg", "appdata", "localappdata", "stdin", "stdout", "stderr",
    "subprocess", "subprocesses", "runtime", "unencoded", "sandboxed", "unsandboxed",
    "installable", "jetbrains", "pycharm", "intellij", "webstorm", "offline", "online",
    "darkmode", "lightmode", "clickable", "resize", "resized", "resizing", "rehighlight",
    "criticmarkup", "flowchart", "digraph", "subgraph", "rankdir", "ok", "vs", "etc",
];

fn common_typos() -> &'static HashMap<&'static str, &'static str> {
    static MAP: OnceLock<HashMap<&'static str, &'static str>> = OnceLock::new();
    MAP.get_or_init(|| COMMON_TYPOS_RAW.iter().copied().collect())
}

fn tech_whitelist() -> &'static HashSet<&'static str> {
    static SET: OnceLock<HashSet<&'static str>> = OnceLock::new();
    SET.get_or_init(|| TECH_WHITELIST_RAW.iter().copied().collect())
}

fn mask_regexes() -> &'static [Regex] {
    static RE: OnceLock<Vec<Regex>> = OnceLock::new();
    RE.get_or_init(|| {
        vec![
            Regex::new(r"^\s*@import\s+.*$").unwrap(),
            Regex::new(r"``[^`\n]*``|`[^`\n]+`").unwrap(),
            Regex::new(r"\$[^$\n]+\$").unwrap(),
            Regex::new(r"</?[A-Za-z][^>\n]*>").unwrap(),
            Regex::new(r"(?i)(?:https?|file|mailto)://[^\s)>\]]+|mailto:[^\s)>\]]+|www\.[^\s)>\]]+").unwrap(),
            Regex::new(r"\]\([^)\n]*\)").unwrap(),
            Regex::new(r"\[![A-Za-z]+\]|\[TOC\]|\[\^[^\]]+\]").unwrap(),
            Regex::new(r"\b\w*_\w*\b").unwrap(),
            Regex::new(r"\b\w*\d\w*\b").unwrap(),
        ]
    })
}

fn plain_word_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"[A-Za-z]+(?:'[A-Za-z]+)?").unwrap())
}

pub fn mask_markdown_line(line: &str) -> String {
    let mut bytes = line.as_bytes().to_vec();
    for re in mask_regexes() {
        let snapshot = String::from_utf8_lossy(&bytes).into_owned();
        for m in re.find_iter(&snapshot) {
            for b in &mut bytes[m.start()..m.end()] {
                if *b < 128 {
                    *b = b' ';
                }
            }
        }
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

fn damerau_distance(a: &str, b: &str) -> usize {
    let a: Vec<u8> = a.bytes().collect();
    let b: Vec<u8> = b.bytes().collect();
    let la = a.len();
    let lb = b.len();
    if la.abs_diff(lb) > 2 {
        return 3;
    }
    let mut prev2: Vec<usize> = Vec::new();
    let mut prev: Vec<usize> = (0..=lb).collect();
    for i in 1..=la {
        let mut curr = vec![0usize; lb + 1];
        curr[0] = i;
        let ai = a[i - 1];
        for j in 1..=lb {
            let cost = usize::from(ai != b[j - 1]);
            let mut val = (prev[j] + 1).min(curr[j - 1] + 1).min(prev[j - 1] + cost);
            if i > 1 && j > 1 && ai == b[j - 2] && a[i - 2] == b[j - 1] {
                val = val.min(prev2[j - 2] + 1);
            }
            curr[j] = val;
        }
        prev2 = prev;
        prev = curr;
    }
    prev[lb]
}

fn is_adjacent_transposition(a: &str, b: &str) -> bool {
    let ab = a.as_bytes();
    let bb = b.as_bytes();
    if ab.len() != bb.len() || ab == bb {
        return false;
    }
    let diffs: Vec<usize> = (0..ab.len()).filter(|&i| ab[i] != bb[i]).collect();
    diffs.len() == 2
        && diffs[1] == diffs[0] + 1
        && ab[diffs[0]] == bb[diffs[1]]
        && ab[diffs[1]] == bb[diffs[0]]
}

fn match_case(original: &str, replacement: &str) -> String {
    if original.is_empty() || replacement.is_empty() {
        return replacement.to_string();
    }
    let all_upper = original.len() > 1 && original.chars().all(|c| !c.is_alphabetic() || c.is_uppercase());
    if replacement.starts_with("I'")
        || replacement.starts_with("I ")
        || replacement.chars().next().is_some_and(|c| c.is_uppercase())
    {
        return if all_upper {
            replacement.to_uppercase()
        } else {
            replacement.to_string()
        };
    }
    if all_upper {
        return replacement.to_uppercase();
    }
    if original.chars().next().is_some_and(|c| c.is_uppercase()) {
        let mut chars = replacement.chars();
        if let Some(first) = chars.next() {
            return first.to_uppercase().to_string() + chars.as_str();
        }
    }
    replacement.to_string()
}

fn edits1(word: &str) -> HashSet<String> {
    let mut out = HashSet::new();
    let bytes = word.as_bytes();
    let n = bytes.len();
    for i in 0..=n {
        let a = &word[..i];
        let b = &word[i..];
        if !b.is_empty() {
            out.insert(format!("{}{}", a, &b[1..]));
            for c in b'a'..=b'z' {
                let mut s = String::with_capacity(n);
                s.push_str(a);
                s.push(c as char);
                s.push_str(&b[1..]);
                out.insert(s);
            }
        }
        if b.len() > 1 {
            let mut s = String::with_capacity(n);
            s.push_str(a);
            s.push(b.as_bytes()[1] as char);
            s.push(b.as_bytes()[0] as char);
            s.push_str(&b[2..]);
            out.insert(s);
        }
        for c in b'a'..=b'z' {
            let mut s = String::with_capacity(n + 1);
            s.push_str(a);
            s.push(c as char);
            s.push_str(b);
            out.insert(s);
        }
    }
    out
}

pub struct SpellChecker {
    words: HashSet<String>,
    sorted_words: Vec<String>,
    pub enabled: bool,
    pub auto_correct_enabled: bool,
    pub custom_words: HashSet<String>,
    pub ignored_words: HashSet<String>,
}

impl SpellChecker {
    pub fn load(support_dir: &Path, custom_words: &[String], enabled: bool, auto_correct: bool) -> Self {
        let mut words = HashSet::new();
        let gz_path = support_dir.join("en_words.txt.gz");
        if let Ok(file) = File::open(&gz_path) {
            let reader = BufReader::new(GzDecoder::new(file));
            for line in reader.lines().map_while(Result::ok) {
                let w = line.trim();
                if !w.is_empty() {
                    words.insert(w.to_ascii_lowercase());
                }
            }
        }
        if words.is_empty() {
            for sys_path in ["/usr/share/dict/words", "/usr/share/dict/american-english"] {
                if let Ok(file) = File::open(sys_path) {
                    let reader = BufReader::new(file);
                    for line in reader.lines().map_while(Result::ok) {
                        let w = line.trim();
                        if !w.is_empty() && w.is_ascii() && w.bytes().all(|b| b.is_ascii_alphabetic()) {
                            words.insert(w.to_ascii_lowercase());
                        }
                    }
                    if !words.is_empty() {
                        break;
                    }
                }
            }
        }
        let mut sorted_words: Vec<String> = words.iter().cloned().collect();
        sorted_words.sort_unstable();
        let custom_set = custom_words
            .iter()
            .map(|w| w.trim().to_ascii_lowercase())
            .filter(|w| !w.is_empty())
            .collect();
        Self {
            words,
            sorted_words,
            enabled,
            auto_correct_enabled: auto_correct,
            custom_words: custom_set,
            ignored_words: HashSet::new(),
        }
    }

    pub fn add_word(&mut self, word: &str) {
        let low = word.trim().to_ascii_lowercase();
        if !low.is_empty() {
            self.custom_words.insert(low);
        }
    }

    pub fn ignore_word(&mut self, word: &str) {
        let low = word.trim().to_ascii_lowercase();
        if !low.is_empty() {
            self.ignored_words.insert(low);
        }
    }

    pub fn should_skip(&self, word: &str) -> bool {
        if word.len() < 2 || !word.is_ascii() {
            return true;
        }
        if word.bytes().any(|b| b.is_ascii_digit()) {
            return true;
        }
        if word.len() >= 2 && word.bytes().all(|b| !b.is_ascii_alphabetic() || b.is_ascii_uppercase()) {
            return true;
        }
        if word.as_bytes()[1..].iter().any(|b| b.is_ascii_uppercase()) {
            return true;
        }
        let low = word.to_ascii_lowercase();
        tech_whitelist().contains(low.as_str())
            || self.custom_words.contains(&low)
            || self.ignored_words.contains(&low)
    }

    pub fn is_correct(&self, word: &str) -> bool {
        if self.should_skip(word) || self.words.is_empty() {
            return true;
        }
        let low = word.to_ascii_lowercase();
        if self.words.contains(&low) {
            return true;
        }
        if let Some(stem) = low.strip_suffix("'s") {
            if self.words.contains(stem) {
                return true;
            }
        }
        if let Some(stem) = low.strip_suffix("n't") {
            if self.words.contains(stem) {
                return true;
            }
        }
        if let Some((base, suffix)) = low.split_once('\'') {
            if matches!(suffix, "re" | "ve" | "ll" | "d" | "m") && self.words.contains(base) {
                return true;
            }
        }
        false
    }

    pub fn find_misspelled(&self, line: &str) -> Vec<(usize, usize, String)> {
        if !self.enabled || self.words.is_empty() {
            return Vec::new();
        }
        let masked = mask_markdown_line(line);
        let bytes = masked.as_bytes();
        let mut results = Vec::new();
        for m in plain_word_re().find_iter(&masked) {
            let start = m.start();
            let end = m.end();
            if start > 0 && (bytes[start - 1].is_ascii_alphanumeric() || bytes[start - 1] == b'_') {
                continue;
            }
            if end < bytes.len() && (bytes[end].is_ascii_alphanumeric() || bytes[end] == b'_') {
                continue;
            }
            let word = m.as_str();
            if !self.is_correct(word) {
                results.push((start, end - start, word.to_string()));
            }
        }
        results
    }

    pub fn word_at_position(&self, line: &str, col_bytes: usize) -> Option<(usize, usize, String)> {
        let masked = mask_markdown_line(line);
        let bytes = masked.as_bytes();
        for m in plain_word_re().find_iter(&masked) {
            let start = m.start();
            let end = m.end();
            if start > 0 && (bytes[start - 1].is_ascii_alphanumeric() || bytes[start - 1] == b'_') {
                continue;
            }
            if end < bytes.len() && (bytes[end].is_ascii_alphanumeric() || bytes[end] == b'_') {
                continue;
            }
            if start <= col_bytes && col_bytes <= end {
                return Some((start, end - start, m.as_str().to_string()));
            }
        }
        None
    }

    pub fn suggestions(&self, word: &str, limit: usize) -> Vec<String> {
        if word.is_empty() || !word.is_ascii() {
            return Vec::new();
        }
        let low = word.to_ascii_lowercase();
        let mut raw_cands: Vec<String> = Vec::new();
        let mut seen = HashSet::new();

        if let Some(&typo) = common_typos().get(low.as_str()) {
            let cased = match_case(word, typo);
            seen.insert(cased.to_ascii_lowercase());
            raw_cands.push(cased);
        }

        if !self.words.is_empty() {
            let e1 = edits1(&low);
            let mut hits1: Vec<String> = e1
                .iter()
                .filter(|cand| self.words.contains(cand.as_str()))
                .cloned()
                .collect();
            hits1.sort_by(|a, b| {
                let ka = (
                    !is_adjacent_transposition(&low, a),
                    a.as_bytes().first() != low.as_bytes().first(),
                    a.len().abs_diff(low.len()),
                    a.as_str(),
                );
                let kb = (
                    !is_adjacent_transposition(&low, b),
                    b.as_bytes().first() != low.as_bytes().first(),
                    b.len().abs_diff(low.len()),
                    b.as_str(),
                );
                ka.cmp(&kb)
            });
            for h in hits1 {
                if raw_cands.len() >= limit {
                    break;
                }
                let cased = match_case(word, &h);
                if seen.insert(cased.to_ascii_lowercase()) {
                    raw_cands.push(cased);
                }
            }
            if raw_cands.len() < limit && low.len() >= 4 {
                let first = low.as_bytes()[0];
                let mut hits2: Vec<(usize, usize, String)> = Vec::new();
                for cand in &self.sorted_words {
                    if cand.len().abs_diff(low.len()) > 2 {
                        continue;
                    }
                    if cand.as_bytes().first() != Some(&first) {
                        continue;
                    }
                    let d = damerau_distance(&low, cand);
                    if d <= 2 && !seen.contains(cand.as_str()) {
                        hits2.push((d, cand.len().abs_diff(low.len()), cand.clone()));
                    }
                }
                hits2.sort_by(|a, b| (a.0, a.1, &a.2).cmp(&(b.0, b.1, &b.2)));
                for (_, _, h) in hits2 {
                    if raw_cands.len() >= limit {
                        break;
                    }
                    let cased = match_case(word, &h);
                    if seen.insert(cased.to_ascii_lowercase()) {
                        raw_cands.push(cased);
                    }
                }
            }
        }
        raw_cands.truncate(limit);
        raw_cands
    }

    pub fn auto_correct(&self, word: &str) -> Option<String> {
        if !self.enabled || !self.auto_correct_enabled || self.is_correct(word) {
            return None;
        }
        let low = word.to_ascii_lowercase();
        if let Some(&typo) = common_typos().get(low.as_str()) {
            return Some(match_case(word, typo));
        }
        if low.len() < 4 || word.chars().next().is_some_and(|c| c.is_uppercase()) {
            return None;
        }
        let e1 = edits1(&low);
        let hits: Vec<&String> = e1.iter().filter(|c| self.words.contains(c.as_str())).collect();
        if hits.len() == 1 {
            return Some(match_case(word, hits[0]));
        }
        let trans: Vec<&&String> = hits
            .iter()
            .filter(|c| is_adjacent_transposition(&low, c))
            .collect();
        if trans.len() == 1 {
            return Some(match_case(word, trans[0]));
        }
        None
    }

    pub fn complete_prefix(&self, prefix: &str, limit: usize) -> Vec<String> {
        if prefix.len() < 2 || !prefix.is_ascii() || !prefix.bytes().all(|b| b.is_ascii_alphabetic()) {
            return Vec::new();
        }
        if self.sorted_words.is_empty() {
            return Vec::new();
        }
        let low = prefix.to_ascii_lowercase();
        let idx = self.sorted_words.partition_point(|w| w.as_str() < low.as_str());
        let mut results = Vec::new();
        let cap = prefix.as_bytes()[0].is_ascii_uppercase();
        for w in &self.sorted_words[idx..] {
            if !w.starts_with(&low) {
                break;
            }
            if w.len() == low.len() {
                continue;
            }
            if cap {
                let mut chars = w.chars();
                if let Some(first) = chars.next() {
                    results.push(first.to_uppercase().to_string() + chars.as_str());
                }
            } else {
                results.push(w.clone());
            }
            if results.len() >= limit {
                break;
            }
        }
        results
    }
}
