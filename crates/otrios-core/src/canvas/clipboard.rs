// SPDX-License-Identifier: LGPL-3.0-only
//! One immutable copied item per client, independent of app mount lifetime.
use super::Result;
use otrios_interfaces::clipboard::*;
#[derive(Default)]
pub struct Clipboard {
    item: Option<Item>,
    generation: u64,
}
impl Clipboard {
    pub fn write(&mut self, item: Item) -> Result<u64> {
        if item.representations.is_empty() || item.representations.len() > MAX_REPRESENTATIONS {
            return Err("Clipboard representation count exceeds the limit".into());
        }
        let mut types = std::collections::BTreeSet::new();
        let mut total = 0usize;
        for r in &item.representations {
            let valid = r.media_type.len() <= 128
                && r.media_type.split('/').count() == 2
                && r.media_type.split('/').all(|s| !s.is_empty())
                && r.media_type.bytes().all(|b| {
                    b.is_ascii_lowercase() || b.is_ascii_digit() || b"/!#$&^_.+-".contains(&b)
                });
            if !valid || !types.insert(&r.media_type) || r.bytes.len() > MAX_REPRESENTATION_BYTES {
                return Err("Invalid clipboard representation".into());
            }
            if r.media_type == TEXT && std::str::from_utf8(&r.bytes).is_err() {
                return Err("Clipboard text must be UTF-8".into());
            }
            total = total
                .checked_add(r.bytes.len())
                .ok_or("Clipboard size overflow")?;
        }
        if total > MAX_ITEM_BYTES {
            return Err("Clipboard item exceeds the byte limit".into());
        }
        self.generation = self
            .generation
            .checked_add(1)
            .ok_or("Clipboard generation exhausted")?;
        self.item = Some(item);
        Ok(self.generation)
    }
    pub fn read(&self, media_type: &str) -> Option<&[u8]> {
        Some(
            &self
                .item
                .as_ref()?
                .representations
                .iter()
                .find(|r| r.media_type == media_type)?
                .bytes,
        )
    }
    pub fn text(&self) -> Option<&str> {
        std::str::from_utf8(self.read(TEXT)?).ok()
    }
    pub fn clear(&mut self) {
        self.item = None;
        self.generation = self.generation.saturating_add(1);
    }
    pub fn generation(&self) -> u64 {
        self.generation
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn multi_representation_replacement_is_atomic_and_clear_retires_it() {
        let mut c = Clipboard::default();
        c.write(Item {
            representations: vec![
                Representation {
                    media_type: "application/x-test".into(),
                    bytes: vec![1, 2, 3],
                },
                Representation {
                    media_type: TEXT.into(),
                    bytes: "Hello 🖊".as_bytes().to_vec(),
                },
            ],
        })
        .unwrap();
        let generation = c.generation();
        assert_eq!(c.text(), Some("Hello 🖊"));
        assert_eq!(c.read("application/x-test"), Some([1, 2, 3].as_slice()));
        let mut invalid = Item::text("replacement");
        invalid
            .representations
            .push(invalid.representations[0].clone());
        assert!(c.write(invalid).is_err());
        assert_eq!(c.generation(), generation);
        assert_eq!(c.text(), Some("Hello 🖊"));
        c.clear();
        assert!(c.text().is_none());
        assert!(c.generation() > generation);
    }
}
