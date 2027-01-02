//! The name of one server among others (375, `[server] name`). The product is Theseus, and every server is one; this is what this
//! one is called by its owner, by the servers it is paired with, and in what it says of its identity. It is a name to call it by,
//! and never what it is known by: that is the key (`identity.rs`).
//!
//! **Every rule about a name is here**: what one may look like ([`check`]), when two are the same to a reader ([`same`]), and which
//! are kept for one key ([`RESERVED`]). Both ends ask [`may_be_called`]: a server of its own name, and of a partner's at the door.

use unicode_normalization::UnicodeNormalization;

/// The names kept for one server each, and the whole fingerprint (`sha256` of `theseus --json identity`) of the key that may have it.
/// A server that is restored has a new key, and has its name among others again once the new fingerprint is here
/// (`docs/design/identity.md`).
const RESERVED: [(&str, &str); 1] = [(
    "Theseus",
    "26ef8593b0e0c247ae7f0103aea3aaafd85ee0417efbbf88fc964d8df237100f",
)];

/// What the program itself calls somebody by where it writes down who said a thing. No server is called so, with or without "the".
const ROLES: [&str; 24] = [
    "owner",
    "user",
    "operator",
    "person",
    "another person",
    "human",
    "you",
    "me",
    "admin",
    "system",
    "harness",
    "assistant",
    "agent",
    "bot",
    "model",
    "tool",
    "task",
    "job",
    "judge",
    "jev",
    "partner",
    "server",
    "outside",
    "author unknown",
];

const LENGTH: std::ops::RangeInclusive<usize> = 2..=32;

/// The alphabet `c` belongs to, a number each; none for what no name is written in. Two of them in one name is how one name is made to
/// look like another. The Chinese and Japanese signs and the Korean ones count as one: they are written together.
fn alphabet(c: char) -> Option<u32> {
    Some(match c {
        'A'..='Z' | 'a'..='z' => 1,
        '\u{c0}'..='\u{17f}' | '\u{218}'..='\u{21b}' | '\u{1e00}'..='\u{1eff}' => 1,
        '\u{370}'..='\u{3ff}' | '\u{1f00}'..='\u{1fff}' => 2,
        '\u{400}'..='\u{52f}' => 3,
        '\u{531}'..='\u{587}' => 4,
        '\u{5b0}'..='\u{5ea}' => 5,
        '\u{620}'..='\u{6ff}' => 6,
        '\u{e00}'..='\u{e7f}' => 7,
        '\u{10a0}'..='\u{10ff}' => 8,
        '\u{1200}'..='\u{139f}' => 9,
        '々' | '\u{3041}'..='\u{30ff}' | '\u{3400}'..='\u{9fff}' | '\u{ac00}'..='\u{d7a3}' => 10,
        // The alphabets of India, one for each 128 signs.
        '\u{900}'..='\u{dff}' => 16 + (c as u32 - 0x900) / 0x80,
        _ => return None,
    })
}

fn separates(c: char) -> bool {
    matches!(c, ' ' | '-' | '\'' | '’')
}

/// Whether `name` can be a server's name, or why not.
pub fn check(name: &str) -> Result<(), String> {
    let read: Vec<char> = name.nfc().collect();
    if !LENGTH.contains(&read.len()) {
        return Err("a name has 2 to 32 characters".into());
    }
    let mut of = None;
    for c in &read {
        let mark = unicode_normalization::char::is_combining_mark(*c);
        match alphabet(*c).filter(|_| c.is_alphabetic() || mark) {
            Some(a) if of.is_some_and(|o| o != a) => {
                return Err("its letters are of one alphabet: this one mixes two".into())
            }
            Some(a) => of = Some(a),
            None if c.is_ascii_digit() || separates(*c) => {}
            None => {
                return Err(format!(
                    "it is made of letters, digits, spaces, hyphens and apostrophes: {c:?} is none of these"
                ))
            }
        }
    }
    if of.is_none() {
        return Err("it has a letter in it".into());
    }
    let ends = [read.first(), read.last()];
    let apart = ends.into_iter().flatten().any(|c| separates(*c))
        || (read.windows(2)).any(|w| separates(w[0]) && separates(w[1]));
    match apart {
        true => Err(
            "a space, a hyphen or an apostrophe stands alone between two other characters".into(),
        ),
        false => Ok(()),
    }
}

/// `name` as a reader takes it in at a glance: no case, no accents, no separators, and one letter for all that are taken for each
/// other. For comparing alone: it is no word, and is shown to nobody.
fn glance(name: &str) -> String {
    let mut out = String::new();
    let accent = |c: &char| matches!(c, '\u{300}'..='\u{36f}');
    let letters = name.nfkd().filter(|c| !accent(c) && !separates(*c));
    for c in letters.flat_map(char::to_lowercase).filter(|c| !accent(c)) {
        let taken_for = match c {
            '0' | 'ø' | 'ο' | 'о' | 'օ' => "o",
            '1' | 'i' | 'ı' | 'ł' | 'ι' | 'і' | 'ӏ' => "l",
            '3' | 'ε' | 'е' | 'є' | 'з' | 'э' => "e",
            '4' | 'α' | 'а' => "a",
            '5' | 'σ' | 'ς' | 'ѕ' => "s",
            '7' | 'ŧ' | 'τ' | 'т' => "t",
            'v' | 'ν' | 'υ' | 'ц' | 'и' | 'ս' => "u",
            'ħ' | 'η' | 'н' | 'һ' | 'ћ' | 'հ' => "h",
            'đ' | 'ð' | 'ԁ' => "d",
            'β' | 'в' | 'ь' => "b",
            'κ' | 'к' | 'ĸ' => "k",
            'μ' | 'м' => "m",
            'ŋ' | 'п' | 'ո' => "n",
            'ρ' | 'р' => "p",
            'χ' | 'х' => "x",
            'с' => "c",
            'ј' => "j",
            'у' | 'ү' => "y",
            'ω' | 'ԝ' => "w",
            'þ' => "th",
            'ß' => "ss",
            'æ' => "ae",
            'œ' => "oe",
            _ => {
                out.push(c);
                continue;
            }
        };
        out.push_str(taken_for);
    }
    out
}

/// Whether a reader would take `a` and `b` for one name.
pub fn same(a: &str, b: &str) -> bool {
    glance(a) == glance(b)
}

/// Whether the server whose key has the whole fingerprint `sha256` may be called `name` by another one, or why not.
pub fn may_be_called(name: &str, sha256: &str) -> Result<(), String> {
    allowed(name, sha256, &RESERVED)
}

fn allowed(name: &str, sha256: &str, reserved: &[(&str, &str)]) -> Result<(), String> {
    check(name)?;
    if ROLES
        .iter()
        .any(|r| same(r, name) || same(&format!("the {r}"), name))
    {
        return Err(format!(
            "{name} is what the program calls somebody, and no server's name"
        ));
    }
    match reserved.iter().find(|(n, _)| same(n, name)) {
        Some((kept, whose)) if *whose != sha256 => Err(format!(
            "the name {kept} is kept for one server, and this one's key is not the key listed for it"
        )),
        _ => Ok(()),
    }
}

/// What keeps this server from being paired by its name, in its owner's words: none when it has one that it may be called by.
pub fn lacks(name: Option<&str>, sha256: &str) -> Option<String> {
    let Some(name) = name else {
        return Some(
            "it has no name of its own yet, and is not paired with another server without one: `[server] name`, or say to \
             Theseus what it is called"
                .into(),
        );
    };
    let why = may_be_called(name, sha256).err()?;
    Some(format!(
        "{why}. It keeps the name here, and no other server is told it or paired with it. Give it another (`[server] name`); or, if \
         it is that server after a restore, its new fingerprint goes into the program's list first (docs/design/identity.md)"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_name_may_look_like() {
        for good in [
            "Halcyon",
            "Theseus",
            "Sea Lantern",
            "Ana's box-2",
            "Zoë",
            "Zoe\u{308}",
            "Ἀργώ",
            "Тесей",
            "दीपक",
            "灯台ランタン",
            "등대",
            "7of9",
        ] {
            assert_eq!(check(good), Ok(()), "{good}");
        }
        let long = "a".repeat(33);
        for (bad, why) in [
            ("", "2 to 32"),
            ("X", "2 to 32"),
            (long.as_str(), "2 to 32"),
            ("Thеseus", "alphabet"), // a Cyrillic е
            ("12", "a letter"),
            ("Halcyon!", "none of these"),
            ("Ｈalcyon", "none of these"), // a wide H
            ("Hal\u{200b}cyon", "none of these"),
            ("Hal\u{202e}cyon", "none of these"),
            ("Hal\ncyon", "none of these"),
            ("Hal cyon\u{301}\u{301}", "none of these"),
            (" Halcyon", "stands alone"),
            ("Hal  cyon", "stands alone"),
            ("Halcyon-", "stands alone"),
        ] {
            let said = check(bad).expect_err(bad);
            assert!(said.contains(why), "{bad:?}: {said}");
        }
    }

    #[test]
    fn what_is_one_name_to_a_reader() {
        for like in [
            "theseus",
            "THESEUS",
            "Thésëus",
            "The-Seus",
            "T h e s e u s",
            "Th3s3u5",
            "7heseus",
            "Thesevs",
            "Þeseus",
            "ΤΗΕΣΕΥΣ",
            "ТНЕЅЕЦЅ",
        ] {
            assert!(same("Theseus", like), "{like}");
        }
        for other in [
            "Thesis",
            "Theseus 2",
            "Perseus",
            "Thesea",
            "Halcyon",
            "Тесей",
        ] {
            assert!(!same("Theseus", other), "{other}");
        }
        assert!(same("Illi", "ILLI") && same("Zoe\u{308}", "Zoë"));
        assert!(!same("की", "का"));
    }

    #[test]
    fn a_reserved_name_is_one_keys() {
        let (ours, theirs) = ("ab".repeat(32), "cd".repeat(32));
        let kept = [("Theseus", ours.as_str())];
        assert_eq!(allowed("Theseus", &ours, &kept), Ok(()));
        for name in ["Theseus", "theseus", "Th3seus", "ΤΗΕΣΕΥΣ"] {
            let why = allowed(name, &theirs, &kept).expect_err(name);
            assert!(why.contains("kept for one server"), "{why}");
        }
        assert_eq!(allowed("Halcyon", &theirs, &kept), Ok(()));
        // A server with no identity has it as little, and of the list itself only its one key does.
        assert!(allowed("Theseus", "", &kept).is_err());
        let (name, key) = RESERVED[0];
        assert_eq!((name, allowed(name, key, &RESERVED)), ("Theseus", Ok(())));
        assert!(allowed(name, &ours, &RESERVED).is_err());
    }

    /// The list itself: each name is one, and each key is a whole fingerprint.
    #[test]
    fn the_list_is_whole() {
        for (n, (name, key)) in RESERVED.iter().enumerate() {
            assert_eq!(check(name), Ok(()));
            let hex = |b: u8| b.is_ascii_digit() || (b'a'..=b'f').contains(&b);
            assert!(key.len() == 64 && key.bytes().all(hex));
            assert!(!RESERVED[..n].iter().any(|(other, _)| same(other, name)));
        }
    }

    #[test]
    fn no_server_is_called_by_a_role() {
        for role in [
            "owner",
            "The owner",
            "0wner",
            "USER",
            "As-sistant",
            "You",
            "the system",
            "Jev",
        ] {
            assert!(may_be_called(role, "ef").is_err(), "{role}");
        }
        for name in ["Owner's box", "Assistant Two", "Yours", "Personal"] {
            assert_eq!(may_be_called(name, "ef"), Ok(()), "{name}");
        }
    }

    #[test]
    fn a_server_is_told_what_to_do_about_its_name() {
        assert!(lacks(None, "").unwrap().contains("[server] name"));
        assert!(lacks(Some("Theseus"), "ef")
            .unwrap()
            .contains("Give it another"));
        assert_eq!(lacks(Some("Halcyon"), "ef"), None);
    }
}
