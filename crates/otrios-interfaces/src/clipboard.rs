// SPDX-License-Identifier: Apache-2.0
//! Client-local clipboard contracts. Copying does not publish app state.
pub const TEXT: &str = "text/plain";
#[cfg_attr(feature = "layout", derive(serde::Serialize, serde::Deserialize))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Copy,
    Paste,
    CopyLatestMessage,
}
pub const MAX_REPRESENTATIONS: usize = 8;
pub const MAX_REPRESENTATION_BYTES: usize = 16 * 1024 * 1024;
pub const MAX_ITEM_BYTES: usize = 32 * 1024 * 1024;
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Representation {
    pub media_type: String,
    pub bytes: Vec<u8>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub representations: Vec<Representation>,
}
impl Item {
    pub fn text(text: &str) -> Self {
        Self {
            representations: vec![Representation {
                media_type: TEXT.into(),
                bytes: text.as_bytes().to_vec(),
            }],
        }
    }
}
