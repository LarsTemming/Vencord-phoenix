/*
 * Vencord, a Discord client mod
 * Copyright (c) 2026 Vendicated and contributors
 * SPDX-License-Identifier: GPL-3.0-or-later
 */

//! Reads and writes the events Discord sends, which are either JSON or Erlang's external term format (ETF).

use std::collections::HashSet;

use serde_json::{Map, Number, Value};

const LARGEST_SAFE_INTEGER: u64 = (1 << 53) - 1;
const MAX_DEPTH: usize = 64;

/// JavaScript gets large integers and atoms as strings. This remembers which keys had them, to write them back the same way.
#[derive(Default)]
pub struct Style {
    integers: HashSet<String>,
    atoms: HashSet<String>,
    atom_keys: HashSet<String>,
    null: Option<String>,
}

pub fn decode(bytes: &[u8], style: &mut Style) -> Option<Map<String, Value>> {
    let value = if bytes.first() == Some(&131) {
        let mut reader = Reader { bytes: &bytes[1..], style };
        let value = reader.term("", 0)?;
        reader.bytes.is_empty().then_some(value)?
    } else {
        let mut value = serde_json::from_slice(bytes).ok()?;
        protect_integers(&mut value, "", style);
        value
    };
    match value {
        Value::Object(event) => Some(event),
        _ => None,
    }
}

/// `is_etf` has to be the format that the event came in.
pub fn encode(event: Map<String, Value>, is_etf: bool, style: &Style) -> Option<Vec<u8>> {
    let mut value = Value::Object(event);
    if is_etf {
        let mut bytes = vec![131];
        write_term(&mut bytes, &value, "", style)?;
        return Some(bytes);
    }
    restore_integers(&mut value, "", style);
    serde_json::to_vec(&value).ok()
}

fn integer(value: i128, key: &str, style: &mut Style) -> Value {
    if value.unsigned_abs() > u128::from(LARGEST_SAFE_INTEGER) {
        style.integers.insert(key.into());
        return Value::String(value.to_string());
    }
    Value::Number(Number::from(value as i64))
}

/// The number that `text` stands for, if values of `key` were sent as large integers.
fn as_integer(text: &str, key: &str, style: &Style) -> Option<i128> {
    let number: i128 = text.parse().ok().filter(|_| style.integers.contains(key))?;
    (number.to_string() == text).then_some(number)
}

pub fn protect_integers(value: &mut Value, key: &str, style: &mut Style) {
    match value {
        Value::Number(number) => {
            if let Some(large) = number.as_i128() {
                *value = integer(large, key, style);
            }
        }
        Value::Array(items) => items.iter_mut().for_each(|item| protect_integers(item, key, style)),
        Value::Object(map) => map.iter_mut().for_each(|(key, item)| protect_integers(item, key, style)),
        _ => {}
    }
}

pub fn restore_integers(value: &mut Value, key: &str, style: &Style) {
    match value {
        Value::String(text) => {
            if let Some(number) = as_integer(text, key, style).and_then(Number::from_i128) {
                *value = Value::Number(number);
            }
        }
        Value::Array(items) => items.iter_mut().for_each(|item| restore_integers(item, key, style)),
        Value::Object(map) => map.iter_mut().for_each(|(key, item)| restore_integers(item, key, style)),
        _ => {}
    }
}

struct Reader<'a> {
    bytes: &'a [u8],
    style: &'a mut Style,
}

impl<'a> Reader<'a> {
    fn take(&mut self, length: usize) -> Option<&'a [u8]> {
        let (taken, rest) = self.bytes.split_at_checked(length)?;
        self.bytes = rest;
        Some(taken)
    }

    fn number(&mut self, length: usize) -> Option<usize> {
        Some(self.take(length)?.iter().fold(0, |number, &byte| number << 8 | usize::from(byte)))
    }

    fn text(&mut self, length: usize) -> Option<String> {
        String::from_utf8(self.take(length)?.to_vec()).ok()
    }

    fn atom(&mut self, tag: u8) -> Option<String> {
        let length = self.number(if matches!(tag, 100 | 118) { 2 } else { 1 })?;
        self.text(length)
    }

    fn key(&mut self) -> Option<String> {
        match self.number(1)? as u8 {
            tag @ (100 | 115 | 118 | 119) => {
                let key = self.atom(tag)?;
                self.style.atom_keys.insert(key.clone());
                Some(key)
            }
            109 => {
                let length = self.number(4)?;
                self.text(length)
            }
            _ => None,
        }
    }

    fn list(&mut self, length: usize, key: &str, depth: usize) -> Option<Value> {
        (0..length).map(|_| self.term(key, depth + 1)).collect::<Option<Vec<_>>>().map(Value::Array)
    }

    /// Returns nothing for anything that Discord isn't known to send, so that such events stay as they are.
    fn term(&mut self, key: &str, depth: usize) -> Option<Value> {
        if depth > MAX_DEPTH {
            return None;
        }
        Some(match self.number(1)? as u8 {
            70 => Value::Number(Number::from_f64(f64::from_be_bytes(self.take(8)?.try_into().ok()?))?),
            97 => Value::from(self.number(1)?),
            98 => Value::from(i32::from_be_bytes(self.take(4)?.try_into().ok()?)),
            110 => {
                let (length, sign) = (self.number(1)?, self.number(1)?);
                let digits = self.take(length).filter(|digits| digits.len() <= 8)?;
                let number = digits.iter().rev().fold(0, |number, &byte| number << 8 | i128::from(byte));
                integer(if sign == 0 { number } else { -number }, key, self.style)
            }
            tag @ (100 | 115 | 118 | 119) => match self.atom(tag)?.as_str() {
                "true" => Value::Bool(true),
                "false" => Value::Bool(false),
                null @ ("nil" | "null") => {
                    self.style.null = Some(null.into());
                    Value::Null
                }
                atom => {
                    self.style.atoms.insert(key.into());
                    Value::String(atom.into())
                }
            },
            109 => {
                let length = self.number(4)?;
                Value::String(self.text(length)?)
            }
            106 => Value::Array(Vec::new()),
            // Lists of small integers are sent as a string of bytes
            107 => {
                let length = self.number(2)?;
                Value::Array(self.take(length)?.iter().map(|&byte| Value::from(byte)).collect())
            }
            108 => {
                let length = self.number(4)?;
                let list = self.list(length, key, depth)?;
                (self.number(1)? == 106).then_some(list)?
            }
            116 => {
                let mut map = Map::new();
                for _ in 0..self.number(4)? {
                    let key = self.key()?;
                    let value = self.term(&key, depth + 1)?;
                    map.insert(key, value);
                }
                Value::Object(map)
            }
            _ => return None,
        })
    }
}

fn write_atom(bytes: &mut Vec<u8>, atom: &str) -> Option<()> {
    bytes.extend([115, u8::try_from(atom.len()).ok()?]);
    bytes.extend(atom.as_bytes());
    Some(())
}

fn write_text(bytes: &mut Vec<u8>, text: &str) {
    bytes.push(109);
    bytes.extend((text.len() as u32).to_be_bytes());
    bytes.extend(text.as_bytes());
}

fn write_integer(bytes: &mut Vec<u8>, number: i128) -> Option<()> {
    if let Ok(small) = u8::try_from(number) {
        bytes.extend([97, small]);
    } else if let Ok(medium) = i32::try_from(number) {
        bytes.push(98);
        bytes.extend(medium.to_be_bytes());
    } else {
        let digits = u64::try_from(number.unsigned_abs()).ok()?.to_le_bytes();
        let length = 8 - digits.iter().rev().take_while(|&&byte| byte == 0).count();
        bytes.extend([110, length as u8, u8::from(number < 0)]);
        bytes.extend(&digits[..length]);
    }
    Some(())
}

fn write_term(bytes: &mut Vec<u8>, value: &Value, key: &str, style: &Style) -> Option<()> {
    match value {
        Value::Null => write_atom(bytes, style.null.as_deref().unwrap_or("nil"))?,
        Value::Bool(value) => write_atom(bytes, if *value { "true" } else { "false" })?,
        Value::Number(number) => match number.as_i128() {
            Some(number) => write_integer(bytes, number)?,
            None => {
                bytes.push(70);
                bytes.extend(number.as_f64()?.to_be_bytes());
            }
        },
        Value::String(text) => match as_integer(text, key, style) {
            Some(number) => write_integer(bytes, number)?,
            None if style.atoms.contains(key) => write_atom(bytes, text)?,
            None => write_text(bytes, text),
        },
        Value::Array(items) => {
            if !items.is_empty() {
                bytes.push(108);
                bytes.extend((items.len() as u32).to_be_bytes());
                items.iter().try_for_each(|item| write_term(bytes, item, key, style))?;
            }
            bytes.push(106);
        }
        Value::Object(map) => {
            bytes.push(116);
            bytes.extend((map.len() as u32).to_be_bytes());
            for (key, item) in map {
                if style.atom_keys.contains(key) {
                    write_atom(bytes, key)?
                } else {
                    write_text(bytes, key)
                }
                write_term(bytes, item, key, style)?;
            }
        }
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_events_back_unchanged() {
        let json = br#"{"d":{"id":"12345678901234567","list":[],"n":1.5,"nonce":1234567890123456789},"op":0,"t":"X"}"#;
        let mut style = Style::default();
        let event = decode(json, &mut style).unwrap();
        assert_eq!(event["d"]["nonce"], "1234567890123456789");
        assert_eq!(encode(event, false, &style).unwrap(), json);

        let mut etf = vec![131, 116, 0, 0, 0, 2, 115, 1, b'd', 116, 0, 0, 0, 5];
        etf.extend([109, 0, 0, 0, 1, b'a', 109, 0, 0, 0, 2, 0xc3, 0xa9]);
        etf.extend([109, 0, 0, 0, 1, b'b', 108, 0, 0, 0, 1, 98, 0xff, 0xff, 0xff, 0xff, 106]);
        etf.extend([109, 0, 0, 0, 1, b'c', 115, 3, b'n', b'i', b'l']);
        etf.extend([109, 0, 0, 0, 2, b'i', b'd', 110, 8, 0, 1, 2, 3, 4, 5, 6, 7, 8]);
        etf.extend([109, 0, 0, 0, 1, b'z', 97, 7]);
        etf.extend([115, 1, b't', 115, 1, b'X']);
        let event = decode(&etf, &mut style).unwrap();
        assert_eq!(event["d"]["id"], 0x0807_0605_0403_0201_u64.to_string());
        assert_eq!(event["t"], "X");
        assert_eq!(encode(event, true, &style).unwrap(), etf);
    }

    #[test]
    fn rejects_broken_events() {
        for bytes in
            [&[131, 116, 0xff, 0xff, 0xff, 0xff][..], &[131, 104, 0], &[131, 109, 0, 0, 0, 9, 1], b"{", b"[]", b""]
        {
            assert!(decode(bytes, &mut Style::default()).is_none());
        }
        let mut nested = vec![131];
        nested.extend([108, 0, 0, 0, 1].repeat(100_000));
        assert!(decode(&nested, &mut Style::default()).is_none());
    }
}
