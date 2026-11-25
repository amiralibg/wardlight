//! Password and passphrase generation, plus a strength estimate.

use rand::Rng;
use rand::rngs::OsRng;
use rand::seq::SliceRandom;

use crate::Hidden;

const LOWER: &str = "abcdefghijklmnopqrstuvwxyz";
const UPPER: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZ";
const DIGITS: &str = "0123456789";
const SYMBOLS: &str = "!@#$%^&*()-_=+[]{};:,.?/~";
const AMBIGUOUS: &str = "Il1O0o|`'\"";

static WORDS_RAW: &str = include_str!("eff_large_wordlist.txt");

/// The EFF large wordlist (7,776 words, 12.9 bits each).
pub fn words() -> impl Iterator<Item = &'static str> {
    WORDS_RAW.lines().filter(|l| !l.is_empty())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PasswordRules {
    pub length: usize,
    pub lower: bool,
    pub upper: bool,
    pub digits: bool,
    pub symbols: bool,
    pub avoid_ambiguous: bool,
}

impl Default for PasswordRules {
    fn default() -> Self {
        Self { length: 20, lower: true, upper: true, digits: true, symbols: true, avoid_ambiguous: true }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PassphraseRules {
    pub words: usize,
    pub separator: String,
    pub capitalize: bool,
    pub include_number: bool,
}

impl Default for PassphraseRules {
    fn default() -> Self {
        Self { words: 5, separator: "-".into(), capitalize: true, include_number: true }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Recipe {
    Password(PasswordRules),
    Passphrase(PassphraseRules),
}

impl Default for Recipe {
    fn default() -> Self {
        Recipe::Password(PasswordRules::default())
    }
}

fn sets(r: &PasswordRules) -> Vec<Vec<char>> {
    let mut out = Vec::new();
    for (on, s) in [(r.lower, LOWER), (r.upper, UPPER), (r.digits, DIGITS), (r.symbols, SYMBOLS)] {
        if on {
            let v: Vec<char> = s.chars().filter(|c| !(r.avoid_ambiguous && AMBIGUOUS.contains(*c))).collect();
            out.push(v);
        }
    }
    if out.is_empty() {
        out.push(LOWER.chars().collect());
    }
    out
}

/// Generates a secret from OS randomness. Every enabled character set
/// appears at least once (when the length allows).
pub fn generate(recipe: &Recipe) -> Hidden {
    let rng = &mut OsRng;
    match recipe {
        Recipe::Password(r) => {
            let sets = sets(r);
            let len = r.length.clamp(4, 256);
            let pool: Vec<char> = sets.iter().flatten().copied().collect();
            let mut chars: Vec<char> = sets.iter().take(len).map(|s| *s.choose(rng).unwrap()).collect();
            while chars.len() < len {
                chars.push(*pool.choose(rng).unwrap());
            }
            chars.shuffle(rng);
            Hidden::new(chars.into_iter().collect::<String>())
        }
        Recipe::Passphrase(r) => {
            let list: Vec<&str> = words().collect();
            let n = r.words.clamp(3, 20);
            let mut parts: Vec<String> = (0..n)
                .map(|_| {
                    let w = *list.choose(rng).unwrap();
                    if r.capitalize {
                        let mut c = w.chars();
                        c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
                    } else {
                        w.to_owned()
                    }
                })
                .collect();
            if r.include_number {
                let i = rng.gen_range(0..parts.len());
                parts[i].push_str(&rng.gen_range(0..10).to_string());
            }
            Hidden::new(parts.join(&r.separator))
        }
    }
}

/// Entropy of the recipe itself (what an attacker who knows the settings faces).
pub fn recipe_bits(recipe: &Recipe) -> f64 {
    match recipe {
        Recipe::Password(r) => {
            let pool: usize = sets(r).iter().map(Vec::len).sum();
            r.length.clamp(4, 256) as f64 * (pool as f64).log2()
        }
        Recipe::Passphrase(r) => {
            let w = r.words.clamp(3, 20) as f64;
            w * 7776f64.log2() + if r.include_number { (10.0 * w).log2() } else { 0.0 }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Strength {
    VeryWeak,
    Weak,
    Fair,
    Strong,
    VeryStrong,
}

impl Strength {
    pub fn from_bits(bits: f64) -> Self {
        match bits {
            b if b < 28.0 => Strength::VeryWeak,
            b if b < 45.0 => Strength::Weak,
            b if b < 60.0 => Strength::Fair,
            b if b < 80.0 => Strength::Strong,
            _ => Strength::VeryStrong,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Strength::VeryWeak => "Very weak",
            Strength::Weak => "Weak",
            Strength::Fair => "Fair",
            Strength::Strong => "Strong",
            Strength::VeryStrong => "Very strong",
        }
    }

    /// 0..=4, for meters.
    pub fn score(self) -> u8 {
        self as u8
    }
}

const COMMON: [&str; 24] = [
    "password", "123456", "qwerty", "letmein", "welcome", "admin", "iloveyou", "monkey", "dragon", "football", "baseball", "abc123",
    "master", "sunshine", "princess", "shadow", "trustno1", "superman", "hello", "freedom", "whatever", "passw0rd", "login", "secret",
];

/// A rough estimate of a typed password's strength in bits. Penalizes
/// repeats, keyboard/alphabet runs and common passwords; recognizes
/// passphrases made of dictionary words.
pub fn estimate_bits(pw: &str) -> f64 {
    if pw.is_empty() {
        return 0.0;
    }
    let lower = pw.to_lowercase();
    if COMMON.iter().any(|c| lower.contains(c)) && pw.chars().count() < 14 {
        return 8.0;
    }
    // Passphrase: split on non-letters and count dictionary words.
    let tokens: Vec<&str> = lower.split(|c: char| !c.is_alphabetic()).filter(|t| t.len() >= 3).collect();
    if tokens.len() >= 3 {
        let dict = words();
        let known: std::collections::HashSet<&str> = dict.collect();
        let n = tokens.iter().filter(|t| known.contains(*t)).count();
        if n >= 3 {
            return n as f64 * 7776f64.log2() + (tokens.len() - n) as f64 * 20.0;
        }
    }
    let mut pool = 0;
    if pw.chars().any(|c| c.is_ascii_lowercase()) {
        pool += 26;
    }
    if pw.chars().any(|c| c.is_ascii_uppercase()) {
        pool += 26;
    }
    if pw.chars().any(|c| c.is_ascii_digit()) {
        pool += 10;
    }
    if pw.chars().any(|c| c.is_ascii_punctuation() || c == ' ') {
        pool += 33;
    }
    if !pw.is_ascii() {
        pool += 100;
    }
    // Effective length: runs and repeats count for little.
    let chars: Vec<char> = pw.chars().collect();
    let mut effective = 1.0;
    for w in chars.windows(2) {
        let (a, b) = (w[0] as i32, w[1] as i32);
        effective += if a == b || (b - a).abs() == 1 { 0.25 } else { 1.0 };
    }
    effective * (pool.max(1) as f64).log2()
}

pub fn strength(pw: &str) -> Strength {
    Strength::from_bits(estimate_bits(pw))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn passwords_honor_rules() {
        for _ in 0..50 {
            let r = PasswordRules { length: 12, symbols: false, ..PasswordRules::default() };
            let p = generate(&Recipe::Password(r));
            let s = p.expose();
            assert_eq!(s.chars().count(), 12);
            assert!(s.chars().any(|c| c.is_ascii_lowercase()));
            assert!(s.chars().any(|c| c.is_ascii_uppercase()));
            assert!(s.chars().any(|c| c.is_ascii_digit()));
            assert!(s.chars().all(|c| c.is_ascii_alphanumeric()));
            assert!(!s.chars().any(|c| AMBIGUOUS.contains(c)));
        }
        let only_digits = PasswordRules { length: 6, lower: false, upper: false, digits: true, symbols: false, avoid_ambiguous: false };
        assert!(generate(&Recipe::Password(only_digits)).expose().chars().all(|c| c.is_ascii_digit()));
    }

    #[test]
    fn passphrases() {
        assert_eq!(words().count(), 7776);
        let p =
            generate(&Recipe::Passphrase(PassphraseRules { words: 4, separator: " ".into(), capitalize: false, include_number: false }));
        assert_eq!(p.expose().split(' ').count(), 4);
        assert!(recipe_bits(&Recipe::Passphrase(PassphraseRules::default())) > 64.0);
    }

    #[test]
    fn strength_ordering() {
        assert_eq!(strength(""), Strength::VeryWeak);
        assert_eq!(strength("password1"), Strength::VeryWeak);
        assert!(strength("abcdefgh") < Strength::Fair);
        // Four diceware words are ~52 bits: honest "Fair". The default five-word recipe is Strong.
        assert_eq!(strength("correct-horse-battery-staple"), Strength::Fair);
        assert!(strength(generate(&Recipe::Passphrase(PassphraseRules::default())).expose()) >= Strength::Strong);
        assert_eq!(strength(generate(&Recipe::default()).expose()), Strength::VeryStrong);
    }
}
