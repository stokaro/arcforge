//! Files dragged onto a surface of the application (ArcForge addition).
//!
//! Some compositors, Mutter among them, send the events of a seat only to
//! the data device the client created last for it. The clipboard's device is
//! usually that one, so it also takes the drags that carry files: a
//! `text/uri-list` drag is read as soon as it enters, offered as a copy, and
//! its local `file:` URIs are given to the handler the application set.
//! Without a handler, drags are left alone, as before.

use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

/// The MIME type of a list of files.
pub(crate) const URI_LIST: &str = "text/uri-list";

/// A longer list is refused; no drag of files needs more.
pub(crate) const LIST_LIMIT: usize = 16 << 20;

/// What happens to a drag of files over one surface. The surface is the
/// address of its `wl_surface` proxy, as `ObjectId::as_ptr` and the
/// window's raw handle give it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileDrag {
    /// A drag entered the surface. The handler's answer says whether the
    /// surface takes files; the other events are not answered.
    Entered { surface: usize },
    /// The files of the drag over the surface, once their list was read.
    Hovered { surface: usize, paths: Vec<PathBuf> },
    /// The drag left the surface, or was canceled, after `Hovered`.
    Left { surface: usize },
    /// The files were dropped on the surface.
    Dropped { surface: usize, paths: Vec<PathBuf> },
}

type Handler = Arc<dyn Fn(FileDrag) -> bool + Send + Sync>;

static HANDLER: Mutex<Option<Handler>> = Mutex::new(None);

/// Take the files dragged onto the application's surfaces. The handler runs
/// on the clipboard's thread; it replaces an earlier one.
pub fn set_file_drop_handler(handler: impl Fn(FileDrag) -> bool + Send + Sync + 'static) {
    *HANDLER.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(Arc::new(handler));
}

/// Give the event to the handler: `None` when there is none.
pub(crate) fn report(event: FileDrag) -> Option<bool> {
    let handler = HANDLER.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone()?;
    Some(handler(event))
}

/// The local paths of the `file:` URIs in a `text/uri-list`.
pub(crate) fn decode_uri_list(list: &[u8]) -> Vec<PathBuf> {
    list.split(|byte| *byte == b'\n')
        .map(|line| line.strip_suffix(b"\r").unwrap_or(line))
        .filter(|line| !line.is_empty() && !line.starts_with(b"#"))
        .filter_map(file_uri_path)
        .collect()
}

/// The path of a `file:` URI on this machine.
fn file_uri_path(uri: &[u8]) -> Option<PathBuf> {
    let rest = uri.strip_prefix(b"file:")?;
    let path = match rest.strip_prefix(b"//") {
        Some(authority) => {
            let start = authority.iter().position(|byte| *byte == b'/')?;
            let host = &authority[..start];
            if !host.is_empty() && host != b"localhost" {
                return None;
            }
            &authority[start..]
        },
        None => rest,
    };
    if !path.starts_with(b"/") {
        return None;
    }
    let mut decoded = Vec::with_capacity(path.len());
    let mut bytes = path.iter();
    while let Some(&byte) = bytes.next() {
        if byte == b'%' {
            let high = (*bytes.next()? as char).to_digit(16)?;
            let low = (*bytes.next()? as char).to_digit(16)?;
            decoded.push((high * 16 + low) as u8);
        } else {
            decoded.push(byte);
        }
    }
    Some(PathBuf::from(OsString::from_vec(decoded)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_uri_list_gives_the_local_files() {
        let list = b"# from a file manager\r\nfile:///home/user/A%20b.txt\r\nfile://localhost/tmp/\
                     %C3%A9t%C3%A9\r\nhttps://example.com/x\r\nfile://other/share/x\r\nfile:/plain\n";
        assert_eq!(
            decode_uri_list(list),
            [
                PathBuf::from("/home/user/A b.txt"),
                PathBuf::from("/tmp/été"),
                PathBuf::from("/plain"),
            ]
        );
    }

    #[test]
    fn a_malformed_escape_is_left_out() {
        assert_eq!(
            decode_uri_list(b"file:///a%2\r\nfile:///b%zz\r\nfile:///c"),
            [PathBuf::from("/c")]
        );
    }
}
