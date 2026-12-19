//! mpv's value types: formats, nodes and events.

use super::*;

/// Format used when observing a property.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MpvFormat {
    None,
    String,
    Flag,
    Int64,
    Double,
    Node,
}

impl MpvFormat {
    pub(super) fn raw(self) -> c_int {
        match self {
            MpvFormat::None => FORMAT_NONE,
            MpvFormat::String => FORMAT_STRING,
            MpvFormat::Flag => FORMAT_FLAG,
            MpvFormat::Int64 => FORMAT_INT64,
            MpvFormat::Double => FORMAT_DOUBLE,
            MpvFormat::Node => FORMAT_NODE,
        }
    }
}

/// An owned copy of an `mpv_node` tree.
#[derive(Debug, Clone, PartialEq)]
pub enum MpvNode {
    None,
    String(String),
    Flag(bool),
    Int(i64),
    Double(f64),
    Array(Vec<MpvNode>),
    Map(Vec<(String, MpvNode)>),
    Bytes(Vec<u8>),
}

impl MpvNode {
    /// Value for `key` when this is a map.
    pub fn get(&self, key: &str) -> Option<&MpvNode> {
        match self {
            MpvNode::Map(m) => m.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            MpvNode::String(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            MpvNode::Flag(b) => Some(*b),
            _ => None,
        }
    }

    pub fn as_i64(&self) -> Option<i64> {
        match self {
            MpvNode::Int(i) => Some(*i),
            MpvNode::Double(d) => Some(*d as i64),
            _ => None,
        }
    }

    pub fn as_f64(&self) -> Option<f64> {
        match self {
            MpvNode::Double(d) => Some(*d),
            MpvNode::Int(i) => Some(*i as f64),
            _ => None,
        }
    }

    pub fn as_array(&self) -> Option<&[MpvNode]> {
        match self {
            MpvNode::Array(a) => Some(a),
            _ => None,
        }
    }
}

/// Why a file stopped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EndFileReason {
    Eof,
    Stop,
    Quit,
    Error,
    Redirect,
    Unknown(i32),
}

/// An owned libmpv event.
#[derive(Debug, Clone, PartialEq)]
pub enum MpvEvent {
    None,
    Shutdown,
    StartFile,
    FileLoaded,
    EndFile {
        reason: EndFileReason,
        error: Option<String>,
    },
    PlaybackRestart,
    Seek,
    PropertyChange {
        name: String,
        value: MpvNode,
        reply_id: u64,
    },
    LogMessage {
        prefix: String,
        level: String,
        text: String,
    },
    CommandReply {
        reply_id: u64,
        error: Option<String>,
    },
    /// A registered hook fired; the player is blocked until [`Mpv::hook_continue`] is called with `id`.
    Hook {
        name: String,
        id: u64,
    },
    Other(i32),
}

/// Deep-copies a node tree.
///
/// # Safety
/// `node` must be a valid, initialised `mpv_node` whose children stay alive during the call.
pub(super) unsafe fn convert_node(node: &RawNode) -> MpvNode {
    // SAFETY: the union member read always matches `node.format`, as documented in client.h.
    unsafe {
        match node.format {
            FORMAT_STRING => MpvNode::String(cstr_to_string(node.u.string)),
            FORMAT_FLAG => MpvNode::Flag(node.u.flag != 0),
            FORMAT_INT64 => MpvNode::Int(node.u.int64),
            FORMAT_DOUBLE => MpvNode::Double(node.u.double_),
            FORMAT_NODE_ARRAY | FORMAT_NODE_MAP => {
                let list = node.u.list;
                if list.is_null() {
                    return if node.format == FORMAT_NODE_MAP {
                        MpvNode::Map(vec![])
                    } else {
                        MpvNode::Array(vec![])
                    };
                }
                let num = usize::try_from((*list).num).unwrap_or(0);
                let values: &[RawNode] = if num == 0 || (*list).values.is_null() {
                    &[]
                } else {
                    std::slice::from_raw_parts((*list).values, num)
                };
                if node.format == FORMAT_NODE_ARRAY {
                    MpvNode::Array(values.iter().map(|v| convert_node(v)).collect())
                } else {
                    let keys = (*list).keys;
                    let items = values
                        .iter()
                        .enumerate()
                        .map(|(i, v)| {
                            let key = if keys.is_null() {
                                String::new()
                            } else {
                                cstr_to_string(*keys.add(i))
                            };
                            (key, convert_node(v))
                        })
                        .collect();
                    MpvNode::Map(items)
                }
            }
            FORMAT_BYTE_ARRAY => {
                let ba = node.u.ba;
                if ba.is_null() || (*ba).data.is_null() {
                    MpvNode::Bytes(vec![])
                } else {
                    MpvNode::Bytes(
                        std::slice::from_raw_parts((*ba).data.cast::<u8>(), (*ba).size).to_vec(),
                    )
                }
            }
            _ => MpvNode::None,
        }
    }
}
