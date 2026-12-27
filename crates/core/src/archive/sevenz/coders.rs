//! What the coders of a block are and how they are connected (#1112): a tree
//! from the data of the block to its packed streams. Most blocks are a chain of
//! a method and a filter. BCJ2 takes four streams, each with a method of its own.

use sevenz_rust2::{Block, Coder, EncoderMethod};

use super::forks::{BROTLI_MEMORY, zstd_need};
use super::{ArchiveError, invalid, unsupported};

/// The most coders of a block. 7-Zip makes up to nine: BCJ2 with a method and
/// AES for each of its streams.
const MAX_CODERS: usize = 32;
/// What the BCJ2 decoder keeps of its four streams, which it reads ahead.
const BCJ2_BUFFERS: u64 = 4 * 256 * 1024;
/// Decoded bytes a BCJ filter may read past the end of an entry before it
/// returns the entry's last bytes, at most one IA-64 bundle.
const BCJ_LOOKAHEAD: u64 = 16;
/// What a filter that swaps bytes, and the buffer between two methods, read.
pub(super) const BUFFER_BYTES: usize = 64 * 1024;
/// What PPMd keeps besides the memory that its properties name.
const PPMD_STATE: u64 = 64 * 1024;

/// IDs that the parser has no names for.
mod id {
    pub(super) const SWAP2: &[u8] = &[0x02, 0x03, 0x02];
    pub(super) const SWAP4: &[u8] = &[0x02, 0x03, 0x04];
    /// The short IDs that filters share with XZ.
    pub(super) const X86: &[u8] = &[0x04];
    pub(super) const PPC: &[u8] = &[0x05];
    pub(super) const IA64: &[u8] = &[0x06];
    pub(super) const ARM: &[u8] = &[0x07];
    pub(super) const ARM_THUMB: &[u8] = &[0x08];
    pub(super) const SPARC: &[u8] = &[0x09];
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Method {
    Stored,
    Lzma { dictionary: u32, properties: u8 },
    Lzma2 { dictionary: u32 },
    Bzip2,
    Deflate,
    Deflate64,
    Ppmd { order: u32, memory: u32 },
    Zstd,
    Brotli,
}

/// The window an LZMA or LZMA2 decoder of `size` bytes is given: the
/// dictionary, cut to the size where that is smaller. Every match lies in
/// the data decoded so far, so the cut changes nothing for valid data, and
/// the window, which grows with the output, stays within it.
pub(super) fn window(dictionary: u32, size: u64) -> u32 {
    u32::try_from(size.max(4096)).map_or(dictionary, |size| dictionary.min(size))
}

impl Method {
    fn of(coder: &Coder) -> Result<Self, ArchiveError> {
        // Some writers add bytes that say nothing, as py7zr does for PPMd.
        let method = match (coder.encoder_method_id(), coder.properties()) {
            (EncoderMethod::ID_COPY, _) => Self::Stored,
            (EncoderMethod::ID_LZMA, [properties, a, b, c, d, ..]) => Self::Lzma {
                dictionary: u32::from_le_bytes([*a, *b, *c, *d]),
                properties: *properties,
            },
            (EncoderMethod::ID_LZMA2, [property @ 0..=39, ..]) => {
                let property = u32::from(*property);
                let size = (2 | (property & 1)) << (property / 2 + 11);
                Self::Lzma2 { dictionary: size }
            }
            // 4 GiB less one byte, the largest LZMA2 dictionary.
            (EncoderMethod::ID_LZMA2, [40, ..]) => Self::Lzma2 {
                dictionary: u32::MAX,
            },
            (EncoderMethod::ID_BZIP2, _) => Self::Bzip2,
            (EncoderMethod::ID_DEFLATE, _) => Self::Deflate,
            (EncoderMethod::ID_DEFLATE64, _) => Self::Deflate64,
            (EncoderMethod::ID_PPMD, [order, a, b, c, d, ..])
                if (ppmd_rust::PPMD7_MIN_ORDER..=ppmd_rust::PPMD7_MAX_ORDER)
                    .contains(&u32::from(*order))
                    && (ppmd_rust::PPMD7_MIN_MEM_SIZE..=ppmd_rust::PPMD7_MAX_MEM_SIZE)
                        .contains(&u32::from_le_bytes([*a, *b, *c, *d])) =>
            {
                Self::Ppmd {
                    order: u32::from(*order),
                    memory: u32::from_le_bytes([*a, *b, *c, *d]),
                }
            }
            // The properties are the version and the level of the encoder.
            (EncoderMethod::ID_ZSTD, _) => Self::Zstd,
            (EncoderMethod::ID_BROTLI, _) => Self::Brotli,
            (EncoderMethod::ID_LZMA | EncoderMethod::ID_LZMA2 | EncoderMethod::ID_PPMD, _) => {
                return Err(invalid("invalid compression properties"));
            }
            (id, _) => {
                return Err(unsupported(&format!(
                    "the {} compression method",
                    method_name(id)
                )));
            }
        };
        Ok(method)
    }

    /// The memory decoding `size` bytes takes: the dictionary, or the
    /// size where that is smaller, as a window holds no more than the
    /// data decoded so far and the decoder is given no larger a one, and
    /// the decoder's state: its literal probabilities, 0x300 of two bytes
    /// for each literal state, and 40 KiB besides, as lzma-rust2 counts
    /// it for LZMA2.
    pub(super) fn memory(self, size: u64) -> u64 {
        const STATE: u64 = 40 * 1024;
        let literals = |lc_lp: u8| (0x300_u64 * 2) << lc_lp.min(12);
        match self {
            Self::Stored => 0,
            Self::Lzma {
                dictionary,
                properties,
            } => {
                let lc_lp = properties % 9 + (properties / 9) % 5;
                u64::from(window(dictionary, size)) + literals(lc_lp) + STATE
            }
            // LZMA2 keeps lc + lp at most 4.
            Self::Lzma2 { dictionary } => u64::from(window(dictionary, size)) + literals(4) + STATE,
            // A block of up to 900,000 bytes, kept as four bytes for each,
            // and the decoder's tables, as libbzip2 counts it (3,700 KiB).
            Self::Bzip2 => 3_700 * 1024,
            // The 32 KiB window and the decoder's state.
            Self::Deflate => 64 * 1024,
            // A window of 256 KiB, for matches of up to 64 KiB.
            Self::Deflate64 => 320 * 1024,
            Self::Ppmd { memory, .. } => u64::from(memory) + PPMD_STATE,
            Self::Zstd => zstd_need(size),
            Self::Brotli => BROTLI_MEMORY,
        }
    }

    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Stored => "stored",
            Self::Lzma { .. } => "lzma",
            Self::Lzma2 { .. } => "lzma2",
            Self::Bzip2 => "bzip2",
            Self::Deflate => "deflate",
            Self::Deflate64 => "deflate64",
            Self::Ppmd { .. } => "ppmd",
            Self::Zstd => "zstd",
            Self::Brotli => "brotli",
        }
    }
}

/// The name 7-Zip gives a coder's method, for a refusal; the ID in hex for
/// one it does not know.
fn method_name(id: &[u8]) -> String {
    const NAMES: &[(&[u8], &str)] = &[
        (EncoderMethod::ID_PPMD, "PPMd"),
        (EncoderMethod::ID_DEFLATE64, "Deflate64"),
        (EncoderMethod::ID_BCJ2, "BCJ2"),
        (EncoderMethod::ID_ZSTD, "Zstandard"),
        (EncoderMethod::ID_BROTLI, "Brotli"),
        (EncoderMethod::ID_LZ4, "LZ4"),
        (EncoderMethod::ID_LZS, "LZ5"),
        (EncoderMethod::ID_LIZARD, "Lizard"),
        (EncoderMethod::ID_AES256_SHA256, "7zAES"),
        (EncoderMethod::ID_COPY, "Copy"),
        (EncoderMethod::ID_LZMA, "LZMA"),
        (EncoderMethod::ID_LZMA2, "LZMA2"),
        (EncoderMethod::ID_BZIP2, "BZip2"),
        (EncoderMethod::ID_DEFLATE, "Deflate"),
    ];
    NAMES.iter().find(|(known, _)| *known == id).map_or_else(
        || {
            let hex: String = id.iter().map(|byte| format!("{byte:02X}")).collect();
            format!("unknown ({hex})")
        },
        |(_, name)| (*name).to_owned(),
    )
}

/// The processor whose branches a BCJ filter converts.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Branch {
    X86,
    Arm,
    ArmThumb,
    Arm64,
    PowerPc,
    Sparc,
    Ia64,
    RiscV,
}

/// A filter, which gives as many bytes as it takes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Filter {
    /// `start` is the address of the first byte. 7-Zip writes 0, unless asked.
    Branch {
        branch: Branch,
        start: u32,
    },
    Delta {
        distance: u16,
    },
    /// Turns around the bytes of each unit of 2 or 4.
    Swap {
        unit: u8,
    },
}

impl Filter {
    /// `None` when the coder is no filter.
    fn of(coder: &Coder) -> Option<Result<Self, ArchiveError>> {
        let branch = match coder.encoder_method_id() {
            EncoderMethod::ID_BCJ_X86 | id::X86 => Branch::X86,
            EncoderMethod::ID_BCJ_ARM | id::ARM => Branch::Arm,
            EncoderMethod::ID_BCJ_ARM_THUMB | id::ARM_THUMB => Branch::ArmThumb,
            EncoderMethod::ID_BCJ_ARM64 => Branch::Arm64,
            EncoderMethod::ID_BCJ_PPC | id::PPC => Branch::PowerPc,
            EncoderMethod::ID_BCJ_SPARC | id::SPARC => Branch::Sparc,
            EncoderMethod::ID_BCJ_IA64 | id::IA64 => Branch::Ia64,
            EncoderMethod::ID_BCJ_RISCV => Branch::RiscV,
            EncoderMethod::ID_DELTA => {
                return Some(match coder.properties() {
                    [distance, ..] => Ok(Self::Delta {
                        distance: u16::from(*distance) + 1,
                    }),
                    [] => Err(invalid("invalid Delta filter properties")),
                });
            }
            id::SWAP2 => return Some(Ok(Self::Swap { unit: 2 })),
            id::SWAP4 => return Some(Ok(Self::Swap { unit: 4 })),
            _ => return None,
        };
        let start = match coder.properties() {
            [] => 0,
            [a, b, c, d, ..] => u32::from_le_bytes([*a, *b, *c, *d]),
            _ => {
                let name = Self::Branch { branch, start: 0 }.name();
                return Some(Err(invalid(&format!("invalid {name} filter properties"))));
            }
        };
        Some(Ok(Self::Branch { branch, start }))
    }

    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Branch { branch, .. } => match branch {
                Branch::X86 => "BCJ x86",
                Branch::Arm => "BCJ ARM",
                Branch::ArmThumb => "BCJ ARM Thumb",
                Branch::Arm64 => "BCJ ARM64",
                Branch::PowerPc => "BCJ PowerPC",
                Branch::Sparc => "BCJ SPARC",
                Branch::Ia64 => "BCJ IA-64",
                Branch::RiscV => "BCJ RISC-V",
            },
            Self::Delta { .. } => "Delta",
            Self::Swap { unit: 2 } => "Swap2",
            Self::Swap { .. } => "Swap4",
        }
    }

    /// What it decodes ahead of what it gives.
    fn lookahead(self) -> u64 {
        match self {
            Self::Branch { .. } => BCJ_LOOKAHEAD,
            Self::Delta { .. } => 0,
            Self::Swap { .. } => BUFFER_BYTES as u64,
        }
    }
}

/// A packed stream, from the start of the archive.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Packed {
    pub start: u64,
    pub size: u64,
}

/// Where a coder gets its bytes from.
#[derive(Clone, Debug)]
pub(super) enum Input {
    Packed(Packed),
    Coder(Box<Node>),
}

impl Input {
    fn size(&self) -> u64 {
        match self {
            Self::Packed(packed) => packed.size,
            Self::Coder(node) => node.size,
        }
    }

    fn node(&self) -> Option<&Node> {
        match self {
            Self::Packed(_) => None,
            Self::Coder(node) => Some(node),
        }
    }
}

#[derive(Clone, Debug)]
pub(super) enum Kind {
    /// An AES-256 layer: its properties hold the salt, the IV and the work of
    /// the key derivation.
    Aes {
        properties: Vec<u8>,
        input: Input,
    },
    Method {
        method: Method,
        input: Input,
    },
    Filter {
        filter: Filter,
        input: Input,
    },
    /// Code for x86 without its branches, the targets of its calls and jumps, and
    /// which of them were converted.
    Bcj2([Input; 4]),
}

/// A coder with what it reads.
#[derive(Clone, Debug)]
pub(super) struct Node {
    pub kind: Kind,
    /// How many bytes it gives.
    pub size: u64,
}

impl Node {
    fn inputs(&self) -> &[Input] {
        match &self.kind {
            Kind::Aes { input, .. } | Kind::Method { input, .. } | Kind::Filter { input, .. } => {
                std::slice::from_ref(input)
            }
            Kind::Bcj2(inputs) => inputs,
        }
    }

    /// All coders of the tree, those near the data first.
    fn each<'a>(&'a self, visit: &mut dyn FnMut(&'a Self)) {
        visit(self);
        for node in self.inputs().iter().filter_map(Input::node) {
            node.each(visit);
        }
    }

    /// Whether what it reads can be what it says it gives.
    fn check(&self) -> Result<(), ArchiveError> {
        match &self.kind {
            Kind::Aes { input, .. } => {
                // AES works in blocks of 16 bytes, so the packed stream is
                // the decrypted data padded to the next multiple of 16.
                let packed = input.size();
                if !packed.is_multiple_of(16) || self.size > packed || packed - self.size >= 16 {
                    return Err(invalid("encrypted block sizes do not match"));
                }
            }
            Kind::Filter { input, .. } if input.size() != self.size => {
                return Err(invalid("a filter changes the size of its data"));
            }
            Kind::Bcj2([main, call, jump, _]) => {
                let sum = main.size().checked_add(call.size());
                if sum.and_then(|sum| sum.checked_add(jump.size())) != Some(self.size)
                    || call.size() % 4 != 0
                    || jump.size() % 4 != 0
                {
                    return Err(invalid("the streams of BCJ2 do not fill their block"));
                }
            }
            Kind::Method { .. } | Kind::Filter { .. } => {}
        }
        Ok(())
    }
}

/// How a block is decoded.
#[derive(Clone, Debug)]
pub(super) struct BlockDecoderSpec {
    pub root: Node,
}

impl BlockDecoderSpec {
    /// The tree of `block`, whose packed streams are `packed`. The parser made
    /// sure of one output for each coder and of unique connections.
    pub(super) fn of(block: &Block, packed: &[Packed]) -> Result<Self, ArchiveError> {
        if block.coders.len() > MAX_CODERS {
            return Err(unsupported("a block with more than 32 coders"));
        }
        let mut firsts = Vec::with_capacity(block.coders.len());
        let mut inputs = 0_u64;
        for coder in &block.coders {
            firsts.push(inputs);
            inputs = inputs
                .checked_add(coder.num_in_streams())
                .filter(|&count| count <= 4 * MAX_CODERS as u64)
                .ok_or_else(|| invalid("a coder has too many streams"))?;
        }
        let bound: Vec<(u64, u64)> = block.bind_pairs().collect();
        let mut graph = Graph {
            block,
            packed,
            firsts,
            bound: &bound,
            coders_left: block.coders.len(),
            packed_left: packed.len(),
        };
        // The coder whose output no other one takes gives the data.
        let root = (0..block.coders.len())
            .find(|&index| !bound.iter().any(|&(_, out)| out == index as u64))
            .ok_or_else(|| invalid("the coders of a block form a ring"))?;
        let root = graph.node(root)?;
        if graph.coders_left != 0 || graph.packed_left != 0 {
            return Err(invalid("a coder or a packed stream belongs to no other"));
        }
        Ok(Self { root })
    }

    /// Every coder on the way from the data to a packed stream, for BCJ2 that of
    /// the code itself.
    fn main_path(&self) -> impl Iterator<Item = &Node> {
        std::iter::successors(Some(&self.root), |node| node.inputs()[0].node())
    }

    /// The method that the data, or most of it, is packed with.
    pub(super) fn method(&self) -> Method {
        self.main_path()
            .find_map(|node| match &node.kind {
                Kind::Method { method, .. } => Some(*method),
                _ => None,
            })
            // Some writers encrypt without packing, and leave Copy out.
            .unwrap_or(Method::Stored)
    }

    /// The filters over that method, the one next to it first, as 7-Zip lists
    /// them.
    pub(super) fn filters(&self) -> Vec<&'static str> {
        let mut names: Vec<_> = self
            .main_path()
            .filter_map(|node| match &node.kind {
                Kind::Filter { filter, .. } => Some(filter.name()),
                Kind::Bcj2(_) => Some("BCJ2"),
                Kind::Aes { .. } | Kind::Method { .. } => None,
            })
            .collect();
        names.reverse();
        names
    }

    /// The one filter that a save gives the block when it codes it again. ArcForge
    /// writes no BCJ2, and the plain filter for x86 comes close. Data that had
    /// more than one filter gets none: it only packs less well.
    pub(super) fn filter_to_write(&self) -> Option<Filter> {
        let mut found = self.main_path().filter_map(|node| match &node.kind {
            Kind::Filter { filter, .. } => Some(*filter),
            Kind::Bcj2(_) => Some(Filter::Branch {
                branch: Branch::X86,
                start: 0,
            }),
            Kind::Aes { .. } | Kind::Method { .. } => None,
        });
        match (found.next(), found.next()) {
            (_, Some(_)) => None,
            (filter, None) => filter,
        }
    }

    /// The memory that all coders of the block take at once.
    pub(super) fn memory(&self) -> u64 {
        let mut total = 0_u64;
        self.root.each(&mut |node| {
            total = total.saturating_add(match &node.kind {
                Kind::Method { method, .. } => method.memory(node.size),
                Kind::Bcj2(_) => BCJ2_BUFFERS,
                Kind::Aes { .. } | Kind::Filter { .. } => 0,
            });
        });
        total
    }

    /// How many bytes the methods below other methods give in all.
    pub(super) fn between(&self) -> u64 {
        fn sum(node: &Node, below: bool) -> u64 {
            let own = matches!(node.kind, Kind::Method { .. });
            let inputs = node.inputs().iter().enumerate();
            let rest = inputs.filter_map(|(index, input)| {
                // The last stream of BCJ2 has no byte of the data.
                let packed = own || matches!(node.kind, Kind::Bcj2(_)) && index == 3;
                input.node().map(|node| sum(node, below || packed))
            });
            let given = if own && below { node.size } else { 0 };
            rest.fold(given, u64::saturating_add)
        }
        sum(&self.root, false)
    }

    /// How many bytes can be decoded ahead of the data that is given.
    pub(super) fn lookahead(&self) -> u64 {
        let mut total = 0_u64;
        self.root.each(&mut |node| {
            total += match &node.kind {
                Kind::Filter { filter, .. } => filter.lookahead(),
                Kind::Bcj2(_) => BCJ2_BUFFERS.min(node.size),
                Kind::Aes { .. } | Kind::Method { .. } => 0,
            };
        });
        total
    }
}

/// Follows the connections of a block from its data.
struct Graph<'a> {
    block: &'a Block,
    packed: &'a [Packed],
    /// The number of the first input of each coder.
    firsts: Vec<u64>,
    /// The input that each connected output feeds, as input and output.
    bound: &'a [(u64, u64)],
    coders_left: usize,
    packed_left: usize,
}

impl Graph<'_> {
    fn node(&mut self, index: usize) -> Result<Node, ArchiveError> {
        let coder = (self.block.coders.get(index))
            .ok_or_else(|| invalid("a connection to an unknown coder"))?;
        // Each coder is visited once, so a ring ends here.
        self.coders_left = self
            .coders_left
            .checked_sub(1)
            .ok_or_else(|| invalid("the coders of a block form a ring"))?;
        let first = self.firsts[index];
        let id = coder.encoder_method_id();
        let kind = if id == EncoderMethod::ID_BCJ2 {
            if coder.num_in_streams() != 4 {
                return Err(invalid("BCJ2 without four streams"));
            }
            Kind::Bcj2([
                self.input(first)?,
                self.input(first + 1)?,
                self.input(first + 2)?,
                self.input(first + 3)?,
            ])
        } else {
            let filter = Filter::of(coder).transpose()?;
            let method = if filter.is_some() || id == EncoderMethod::ID_AES256_SHA256 {
                None
            } else {
                Some(Method::of(coder)?)
            };
            if coder.num_in_streams() != 1 {
                return Err(invalid("a coder must have one input stream"));
            }
            let input = self.input(first)?;
            match (filter, method) {
                (Some(filter), _) => Kind::Filter { filter, input },
                (None, Some(method)) => Kind::Method { method, input },
                (None, None) => Kind::Aes {
                    properties: coder.properties().to_vec(),
                    input,
                },
            }
        };
        let node = Node {
            kind,
            size: self.block.get_unpack_size_at_index(index),
        };
        node.check()?;
        Ok(node)
    }

    fn input(&mut self, number: u64) -> Result<Input, ArchiveError> {
        if let Some(&(_, output)) = self.bound.iter().find(|&&(input, _)| input == number) {
            let index = usize::try_from(output).unwrap_or(usize::MAX);
            return Ok(Input::Coder(Box::new(self.node(index)?)));
        }
        let packed = (self.block.packed_streams().iter())
            .position(|&stream| stream == number)
            .and_then(|index| self.packed.get(index))
            .ok_or_else(|| invalid("a coder without data"))?;
        self.packed_left = self
            .packed_left
            .checked_sub(1)
            .ok_or_else(|| invalid("two coders read one packed stream"))?;
        Ok(Input::Packed(*packed))
    }
}
