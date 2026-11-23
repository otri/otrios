// SPDX-License-Identifier: Apache-2.0
//! Bounded shared drawing commands; camera state is deliberately not replicated.
use serde::{Deserialize, Serialize};
pub const MAX_SEGMENTS: usize = 64;
pub const MAX_POINTS: usize = 192;
/// Admission budget for the current 512-node shared scene renderer.
pub const MAX_TEXT_FRAGMENTS: usize = 32;
pub const TEXT_FRAGMENT_BYTES: usize = 240;
pub const COORDINATE_LIMIT: i32 = 262_144; // quarter-pixel world units
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Options {
    pub reference: [u16; 2],
    pub grid: u16,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct Stroke {
    pub epoch: [u8; 16],
    pub id: [u8; 16],
    pub points: Vec<[i32; 2]>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub position: [i32; 2],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub style: Option<Style>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub widths: Vec<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<Text>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub deleted: bool,
}
fn is_zero(v: &[i32; 2]) -> bool {
    *v == [0, 0]
}
fn is_false(v: &bool) -> bool {
    !v
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Style {
    pub color: [u8; 3],
    pub width: u16,
    pub opacity: u8,
    pub variable: bool,
}
impl Default for Style {
    fn default() -> Self {
        Self {
            color: [94, 218, 231],
            width: 12,
            opacity: 255,
            variable: false,
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Text {
    pub value: String,
    pub size: u16,
    pub align: u8,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Value {
    Position([i32; 2]),
    Color([u8; 3]),
    Width(u16),
    Opacity(u8),
    Variable(bool),
    Text(String),
    Size(u16),
    Align(u8),
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Change {
    /// Fence unfinished pre-Clear gestures; inverses always advance, never rewind.
    Epoch {
        next: [u8; 16],
    },
    Create(Stroke),
    Restore(Stroke),
    Delete {
        id: [u8; 16],
        expected: Option<[u8; 32]>,
    },
    Set {
        id: [u8; 16],
        expected: Option<Value>,
        value: Value,
    },
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EditResult {
    pub nonce: [u8; 16],
    pub inverse: Vec<Change>,
    pub error: Option<String>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Command {
    Put(Stroke),
    Clear {
        expected: [u8; 16],
        next: [u8; 16],
    },
    Edit {
        epoch: [u8; 16],
        nonce: [u8; 16],
        changes: Vec<Change>,
    },
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ViewAction {
    Fit,
}
