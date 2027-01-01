//! Valve'ın metin tabanlı KeyValues (VDF/ACF) biçimi için küçük bir okuyucu.

#[derive(Debug, PartialEq)]
pub enum Value {
    Text(String),
    Block(Block),
}

/// Sıralı anahtar-değer listesi. Steam anahtarlarda büyük/küçük harf ayrımı yapmaz.
#[derive(Debug, Default, PartialEq)]
pub struct Block(pub Vec<(String, Value)>);

impl Block {
    fn get(&self, key: &str) -> Option<&Value> {
        self.0
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(key))
            .map(|(_, v)| v)
    }

    pub fn text(&self, key: &str) -> Option<&str> {
        match self.get(key)? {
            Value::Text(text) => Some(text),
            Value::Block(_) => None,
        }
    }

    pub fn block(&self, key: &str) -> Option<&Block> {
        match self.get(key)? {
            Value::Block(block) => Some(block),
            Value::Text(_) => None,
        }
    }
}

enum Token {
    Text(String),
    Open,
    Close,
}

/// Dosya yarım kalmışsa (ör. Steam o anda yazıyorsa) hata döner.
pub fn parse(source: &str) -> Result<Block, String> {
    let tokens = tokenize(source)?;
    let mut stack: Vec<(String, Block)> = Vec::new();
    let mut current = Block::default();
    let mut key: Option<String> = None;

    for token in tokens {
        match (token, key.take()) {
            (Token::Text(text), None) => key = Some(text),
            (Token::Text(text), Some(k)) => current.0.push((k, Value::Text(text))),
            (Token::Open, Some(k)) => stack.push((k, std::mem::take(&mut current))),
            (Token::Open, None) => return Err("beklenmeyen '{'".into()),
            (Token::Close, Some(_)) => return Err("değeri olmayan anahtar".into()),
            (Token::Close, None) => {
                let (k, parent) = stack.pop().ok_or("beklenmeyen '}'")?;
                let finished = std::mem::replace(&mut current, parent);
                current.0.push((k, Value::Block(finished)));
            }
        }
    }
    if !stack.is_empty() || key.is_some() {
        return Err("dosya eksik".into());
    }
    Ok(current)
}

fn tokenize(source: &str) -> Result<Vec<Token>, String> {
    let mut tokens = Vec::new();
    let mut chars = source.trim_start_matches('\u{feff}').chars().peekable();

    while let Some(c) = chars.next() {
        match c {
            c if c.is_whitespace() => {}
            '{' => tokens.push(Token::Open),
            '}' => tokens.push(Token::Close),
            '/' if chars.peek() == Some(&'/') => {
                for c in chars.by_ref() {
                    if c == '\n' {
                        break;
                    }
                }
            }
            '"' => {
                let mut text = String::new();
                loop {
                    match chars.next().ok_or("kapanmamış tırnak")? {
                        '"' => break,
                        '\\' => match chars.next().ok_or("kapanmamış tırnak")? {
                            'n' => text.push('\n'),
                            't' => text.push('\t'),
                            other => text.push(other),
                        },
                        other => text.push(other),
                    }
                }
                tokens.push(Token::Text(text));
            }
            first => {
                let mut text = String::from(first);
                while let Some(&c) = chars.peek() {
                    if c.is_whitespace() || matches!(c, '{' | '}' | '"') {
                        break;
                    }
                    text.push(c);
                    chars.next();
                }
                tokens.push(Token::Text(text));
            }
        }
    }
    Ok(tokens)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_nested_blocks_escapes_and_comments() {
        let root = parse(
            "// yorum\n\"LibraryFolders\"\n{\n  \"0\" { \"path\" \"D:\\\\Oyunlar\\\\Steam\" }\n  sade deger\n}\n",
        )
        .unwrap();
        let folders = root.block("libraryfolders").unwrap();
        assert_eq!(
            folders.block("0").unwrap().text("PATH"),
            Some("D:\\Oyunlar\\Steam")
        );
        assert_eq!(folders.text("sade"), Some("deger"));
    }

    #[test]
    fn rejects_truncated_files() {
        for broken in ["\"a\" {", "\"a\" { \"b\" \"c", "\"a\"", "}", "{ }"] {
            assert!(parse(broken).is_err(), "{broken}");
        }
    }
}
