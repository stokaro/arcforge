//! What each writer can honor and what the chosen settings cost.
//! A missing control never silently substitutes an option from another format.

use serde::Serialize;

use super::CreateOptions;
#[cfg(not(arcforge_variant = "unpacker-free"))]
use super::{CreateCompression, CreateFormat};
#[cfg(not(arcforge_variant = "unpacker-free"))]
use crate::archive::stream::{zip_encoder_memory, zip_lzma_dictionary};

/// The active choice, a fixed property, or the reason there is no control.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(tag = "availability", content = "value", rename_all = "snake_case")]
pub enum WriterControl<T> {
    Selectable(T),
    Fixed(T),
    Unavailable(&'static str),
}

/// Compression settings for a new ZIP or 7z. Sizes are in bytes. Each
/// archive in a batch uses this same plan, sequentially.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct CompressionPlan {
    pub method: &'static str,
    pub level: WriterControl<u8>,
    /// Maximum match distance. Small 7z blocks use a smaller dictionary.
    pub dictionary_bytes: WriterControl<u64>,
    /// Maximum workers for one stream, independent of concurrent operations.
    pub threads: WriterControl<u8>,
    /// For ZIP the per-stream count applies independently to each file.
    pub thread_scope: &'static str,
    /// A limit on grouping whole files. An oversized member gets its own block.
    pub solid_block_bytes: WriterControl<u64>,
    pub volume_bytes: WriterControl<u64>,
    /// Whether a password can protect the listing as well as file contents.
    pub can_encrypt_names: bool,
    /// Estimated encoder workspaces at the maximum dictionary and worker
    /// count. This excludes input chunks, output queues, headers and I/O.
    pub encoder_memory_bytes: Option<u64>,
    /// Independent input chunks used only by the parallel LZMA2 encoder.
    pub chunk_bytes: Option<u64>,
}

const ONE_FILE: &str = "The archive is one file. Choose a part size to write it in parts.";
const STORED: &str = "Stored files do not use a compressor.";

#[cfg(arcforge_variant = "unpacker-free")]
impl CreateOptions {
    /// This edition only reads archives. It has no compression controls
    /// or encoder dependencies, even when it reads shared settings.
    pub fn compression_plan(&self) -> Option<CompressionPlan> {
        None
    }
}

#[cfg(not(arcforge_variant = "unpacker-free"))]
impl CreateOptions {
    /// The same description for the CLI, a saved preset and the desktop.
    /// Other formats retain their own format-specific plans.
    pub fn compression_plan(&self) -> Option<CompressionPlan> {
        use WriterControl::{Fixed, Selectable, Unavailable};
        let mut plan = CompressionPlan {
            method: "Store",
            level: Unavailable(STORED),
            dictionary_bytes: Unavailable(STORED),
            threads: Fixed(1),
            thread_scope: "file",
            solid_block_bytes: Unavailable("ZIP stores each file independently."),
            volume_bytes: match (self.format.volumes_problem(), self.volumes()) {
                (Some(problem), _) => Unavailable(problem),
                (None, Some(volumes)) => Selectable(volumes.size),
                (None, None) => Unavailable(ONE_FILE),
            },
            can_encrypt_names: false,
            encoder_memory_bytes: None,
            chunk_bytes: None,
        };
        match self.format {
            CreateFormat::Zip => {
                (plan.method, plan.level) = match self.compression {
                    CreateCompression::Stored => (plan.method, plan.level),
                    CreateCompression::Deflate { level } => ("Deflate", Selectable(level)),
                    CreateCompression::Bzip2 { level } => ("bzip2", Selectable(level)),
                    CreateCompression::Lzma { level } => ("LZMA", Selectable(level)),
                    CreateCompression::Zstd { level } => ("Zstandard", Selectable(level)),
                };
                plan.dictionary_bytes = match self.compression {
                    CreateCompression::Stored => plan.dictionary_bytes,
                    CreateCompression::Deflate { .. } => Fixed(32 * 1024),
                    CreateCompression::Bzip2 { level } => Fixed(u64::from(level) * 100_000),
                    CreateCompression::Lzma { level } => Fixed(zip_lzma_dictionary(level)),
                    CreateCompression::Zstd { level: 1 } => Fixed(512 * 1024),
                    CreateCompression::Zstd { .. } => Fixed(2 << 20),
                };
                plan.encoder_memory_bytes = zip_encoder_memory(self.compression, None);
            }
            CreateFormat::SevenZip(options) => {
                if options.tuning_problems().next().is_some() {
                    return None;
                }
                plan.thread_scope = "block";
                plan.can_encrypt_names = !options.self_extracting;
                plan.solid_block_bytes = if options.solid {
                    Selectable(options.block_bytes())
                } else {
                    Unavailable("Turn on solid mode to group files in blocks.")
                };
                if options.level != 0 {
                    let workers = options.worker_count();
                    let dictionary = options.dictionary_bytes(u64::MAX);
                    let mut encoder = lzma_rust2::LzmaOptions::with_preset(options.level.into());
                    encoder.dict_size = dictionary;
                    plan.method = "LZMA2";
                    plan.level = Selectable(options.level);
                    plan.dictionary_bytes = Selectable(dictionary.into());
                    plan.threads = Selectable(workers);
                    plan.encoder_memory_bytes =
                        Some(u64::from(encoder.get_memory_usage()) * 1024 * u64::from(workers));
                    plan.chunk_bytes = options.chunk_bytes();
                }
            }
            _ => return None,
        }
        Some(plan)
    }
}

impl CompressionPlan {
    /// A compact cost description for the CLI and the desktop review.
    pub fn description(self) -> String {
        use WriterControl::{Fixed, Selectable};
        use std::fmt::Write as _;
        let mut text = self.method.to_owned();
        if let Selectable(level) = self.level {
            let _ = write!(text, " level {level}");
        }
        match self.dictionary_bytes {
            Fixed(bytes) => {
                let _ = write!(text, ", fixed {} KiB window", bytes / 1024);
            }
            Selectable(bytes) => {
                let _ = write!(text, ", dictionary up to {} KiB", bytes / 1024);
            }
            WriterControl::Unavailable(_) => {}
        }
        if self.method == "Deflate" {
            text.push_str(", one thread per file. Multiple files can compress in parallel");
        } else if let Fixed(1) | Selectable(1) = self.threads {
            text.push_str(", one thread");
        } else if let Selectable(count) = self.threads {
            let _ = write!(text, ", up to {count} threads");
        }
        if let Selectable(bytes) = self.solid_block_bytes {
            let _ = write!(text, ", solid groups up to {bytes} bytes");
        }
        text.push('.');
        if let Some(bytes) = self.encoder_memory_bytes {
            let _ = write!(
                text,
                " Estimated encoder workspaces at full size, {} KiB.",
                bytes / 1024
            );
        }
        if let Some(bytes) = self.chunk_bytes {
            let _ = write!(
                text,
                " Additional buffers use {} MiB input chunks.",
                bytes / (1 << 20)
            );
        }
        text
    }
}
