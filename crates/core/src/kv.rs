//! Valve KeyValues text, the format of Steam's `libraryfolders.vdf`, `loginusers.vdf` and `appmanifest_<id>.acf` (docs/launchers.md).
//! These files lie in a folder every user can write, so the parser treats them as hostile: a hard size cap before any parsing, UTF-8 only,
//! no recursion (an explicit stack), and limits on depth, token count and string length. Anything odd is an error, never a guess.
use std::io::{self, Read};
use std::path::Path;

/// Caps of the three files, measured on the owner's machine at 2.1 KB (acf), 573 B (vdf) and a few hundred bytes (loginusers).
pub const ACF_CAP: u64 = 64 * 1024;
pub const VDF_CAP: u64 = 256 * 1024;

const MAX_DEPTH: usize = 32;
const MAX_TOKENS: usize = 100_000;
const MAX_STRING: usize = 64 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Node {
    Str(String),
    Obj(Vec<(String, Node)>),
}

impl Node {
    /// The value of `key` in an object: case-insensitive, the first of duplicate keys wins (as Valve's own reader does).
    pub fn get(&self, key: &str) -> Option<&Node> {
        match self {
            Node::Obj(v) => v.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, n)| n),
            Node::Str(_) => None,
        }
    }

    pub fn str(&self, key: &str) -> Option<&str> {
        match self.get(key)? {
            Node::Str(s) => Some(s),
            Node::Obj(_) => None,
        }
    }

    pub fn pairs(&self) -> &[(String, Node)] {
        match self {
            Node::Obj(v) => v,
            Node::Str(_) => &[],
        }
    }
}

#[derive(Debug)]
pub enum KvError {
    /// The file could not be opened or read (`NotFound` included).
    Io(io::Error),
    /// Larger than the cap, or not valid KeyValues text.
    Bad(String),
}

impl std::fmt::Display for KvError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            KvError::Io(e) => write!(f, "{e}"),
            KvError::Bad(s) => f.write_str(s),
        }
    }
}

/// Reads at most `cap` bytes of `path` (a larger file is refused before any parsing) and parses them.
pub fn read_file(path: &Path, cap: u64) -> Result<Node, KvError> {
    let mut buf = Vec::new();
    std::fs::File::open(path).and_then(|f| f.take(cap + 1).read_to_end(&mut buf)).map_err(KvError::Io)?;
    if buf.len() as u64 > cap {
        return Err(KvError::Bad(format!("larger than {cap} bytes")));
    }
    parse(&buf).map_err(KvError::Bad)
}

enum Tok {
    Str(String),
    Open,
    Close,
}

fn tokens(text: &str) -> Result<Vec<Tok>, String> {
    let b: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if out.len() > MAX_TOKENS {
            return Err("too many tokens".into());
        }
        match c {
            c if c.is_whitespace() => i += 1,
            '{' => {
                out.push(Tok::Open);
                i += 1;
            }
            '}' => {
                out.push(Tok::Close);
                i += 1;
            }
            '/' if b.get(i + 1) == Some(&'/') => {
                while i < b.len() && b[i] != '\n' {
                    i += 1;
                }
            }
            '[' if b.get(i + 1) == Some(&'$') => {
                // a conditional such as `[$WIN32]`: skipped
                while i < b.len() && b[i] != ']' {
                    i += 1;
                }
                if i == b.len() {
                    return Err("unterminated conditional".into());
                }
                i += 1;
            }
            '"' => {
                i += 1;
                let mut s = String::new();
                loop {
                    let Some(&c) = b.get(i) else { return Err("unterminated string".into()) };
                    i += 1;
                    match c {
                        '"' => break,
                        '\\' => {
                            let Some(&n) = b.get(i) else { return Err("unterminated string".into()) };
                            i += 1;
                            match n {
                                '\\' | '"' => s.push(n),
                                'n' => s.push('\n'),
                                't' => s.push('\t'),
                                // any other escape stays as typed, as Valve's reader keeps it
                                other => {
                                    s.push('\\');
                                    s.push(other);
                                }
                            }
                        }
                        c => s.push(c),
                    }
                    if s.len() > MAX_STRING {
                        return Err("a string is too long".into());
                    }
                }
                out.push(Tok::Str(s));
            }
            _ => {
                let start = i;
                while i < b.len() && !b[i].is_whitespace() && !matches!(b[i], '{' | '}' | '"') {
                    i += 1;
                }
                if i - start > MAX_STRING {
                    return Err("a string is too long".into());
                }
                out.push(Tok::Str(b[start..i].iter().collect()));
            }
        }
    }
    Ok(out)
}

/// Parses KeyValues text into one object holding the top-level pairs. Empty text is an error.
pub fn parse(bytes: &[u8]) -> Result<Node, String> {
    let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    if bytes.contains(&0) {
        return Err("a NUL byte".into());
    }
    let text = std::str::from_utf8(bytes).map_err(|_| "not UTF-8".to_string())?;
    let toks = tokens(text)?;
    if toks.is_empty() {
        return Err("empty".into());
    }
    // each frame: the key the object has in its parent, and its pairs so far
    let mut stack: Vec<(String, Vec<(String, Node)>)> = vec![(String::new(), vec![])];
    let mut pending: Option<String> = None;
    for t in toks {
        match t {
            Tok::Str(s) => match pending.take() {
                None => pending = Some(s),
                Some(k) => stack.last_mut().expect("never empty").1.push((k, Node::Str(s))),
            },
            Tok::Open => {
                let k = pending.take().ok_or("'{' without a key")?;
                if stack.len() > MAX_DEPTH {
                    return Err("nested too deep".into());
                }
                stack.push((k, vec![]));
            }
            Tok::Close => {
                if pending.is_some() {
                    return Err("a key without a value".into());
                }
                if stack.len() == 1 {
                    return Err("an unbalanced '}'".into());
                }
                let (k, items) = stack.pop().expect("checked");
                stack.last_mut().expect("never empty").1.push((k, Node::Obj(items)));
            }
        }
    }
    if pending.is_some() {
        return Err("a key without a value".into());
    }
    if stack.len() != 1 {
        return Err("an unbalanced '{'".into());
    }
    Ok(Node::Obj(stack.pop().expect("one frame").1))
}

#[cfg(test)]
mod tests {
    use super::*;

    // Copies of this machine's files with the account id and paths replaced (docs/launchers.md, measurements).
    const VDF: &str = "\"libraryfolders\"\n{\n\t\"0\"\n\t{\n\t\t\"path\"\t\t\"D:\\\\Steam\"\n\t\t\"label\"\t\t\"\"\n\t\t\"contentid\"\t\t\"123\"\n\t\t\"totalsize\"\t\t\"0\"\n\t\t\"apps\"\n\t\t{\n\t\t\t\"228980\"\t\t\"1\"\n\t\t}\n\t}\n\t\"1\"\n\t{\n\t\t\"path\"\t\t\"E:\\\\Lib\"\n\t}\n}\n";
    const ACF: &str = "\"AppState\"\n{\n\t\"appid\"\t\t\"4242\"\n\t\"Universe\"\t\t\"1\"\n\t\"name\"\t\t\"Lab Game\"\n\t\"StateFlags\"\t\t\"4\"\n\t\"installdir\"\t\t\"Lab Game\"\n\t\"UserConfig\"\n\t{\n\t\t\"language\"\t\t\"english\"\n\t}\n}\n";
    const LOGIN: &str = "\"users\"\n{\n\t\"76561197960265729\"\n\t{\n\t\t\"AccountName\"\t\t\"x\"\n\t\t\"MostRecent\"\t\t\"1\"\n\t}\n}\n";

    fn ok(t: &str) -> Node {
        parse(t.as_bytes()).unwrap()
    }

    #[test]
    fn real_formats() {
        let v = ok(VDF);
        let lf = v.get("LibraryFolders").unwrap();
        assert_eq!(lf.get("0").unwrap().str("path"), Some(r"D:\Steam"));
        assert_eq!(lf.get("1").unwrap().str("PATH"), Some(r"E:\Lib"));
        let a = ok(ACF);
        let s = a.get("appstate").unwrap();
        assert_eq!((s.str("appid"), s.str("installdir")), (Some("4242"), Some("Lab Game")));
        assert_eq!(s.get("UserConfig").unwrap().str("language"), Some("english"));
        let u = ok(LOGIN);
        assert_eq!(u.get("users").unwrap().pairs()[0].1.str("MostRecent"), Some("1"));
    }

    #[test]
    fn hostile_input_is_an_error_not_a_panic() {
        let bad: &[&[u8]] = &[
            b"",
            &[0xEF, 0xBB, 0xBF],
            &[0xFF, 0xFE, b'"', 0, b'a', 0, b'"', 0],
            &[0xC3, 0x28],
            b"\"a\"\0\"b\"",
            b"\"a\"",
            b"\"a",
            b"\"a\\",
            b"\"a\" {",
            b"}",
            b"\"a\" { \"b\" }",
            b"{ \"a\" \"b\" }",
            b"\"a\" { \"b\" \"c\" } }",
            b"[$WIN32",
        ];
        for b in bad {
            assert!(parse(b).is_err(), "{:?}", String::from_utf8_lossy(b));
        }
    }

    #[test]
    fn deep_nesting_and_limits() {
        let deep = "\"a\" { ".repeat(10_000);
        assert_eq!(parse(deep.as_bytes()).unwrap_err(), "nested too deep");
        let ok_depth = format!("{}{}", "\"a\" { ".repeat(MAX_DEPTH), "} ".repeat(MAX_DEPTH));
        assert!(parse(ok_depth.as_bytes()).is_ok());
        let long = format!("\"k\" \"{}\"", "x".repeat(70 * 1024));
        assert_eq!(parse(long.as_bytes()).unwrap_err(), "a string is too long");
        let many = "\"a\" \"b\" ".repeat(MAX_TOKENS / 2 + 1);
        assert_eq!(parse(many.as_bytes()).unwrap_err(), "too many tokens");
        let fine = "\"a\" \"b\" ".repeat(1000);
        assert_eq!(parse(fine.as_bytes()).unwrap().pairs().len(), 1000);
    }

    #[test]
    fn syntax_odds() {
        let n = ok("// a comment\n\"a\" \"1\" // tail\n\"b\" { \"c\" [$WIN32] \"d\" }\nplain 7\n\"a\" \"2\"\n\"e\" \"x\\q\\\\y\\\"z\\n\"");
        assert_eq!(n.str("a"), Some("1"), "the first duplicate wins");
        assert_eq!(n.get("b").unwrap().str("c"), Some("d"));
        assert_eq!(n.str("PLAIN"), Some("7"), "unquoted tokens, case-insensitive lookup");
        assert_eq!(n.str("e"), Some("x\\q\\y\"z\n"), "an unknown escape stays as typed");
        assert_eq!(ok("\u{feff}\"a\" \"b\"").str("a"), Some("b"));
        assert!(n.get("zzz").is_none() && n.str("b").is_none() && Node::Str("x".into()).get("a").is_none());
    }

    #[test]
    fn size_cap_is_checked_before_parsing() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("big.vdf");
        let text = format!("\"a\" \"{}\"", "x".repeat(ACF_CAP as usize));
        std::fs::write(&p, &text).unwrap();
        assert!(matches!(read_file(&p, ACF_CAP), Err(KvError::Bad(m)) if m.contains("larger")));
        assert!(read_file(&p, VDF_CAP).is_ok(), "under the larger cap");
        std::fs::write(&p, "x".repeat(ACF_CAP as usize + 1)).unwrap();
        assert!(matches!(read_file(&p, ACF_CAP), Err(KvError::Bad(m)) if m.contains("larger")), "cap + 1 bytes");
        assert!(matches!(read_file(&dir.path().join("none"), ACF_CAP), Err(KvError::Io(e)) if e.kind() == io::ErrorKind::NotFound));
    }
}
