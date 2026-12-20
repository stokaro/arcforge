# ArcForge C library

`arcforge-ffi` builds `libarcforge`, the C library over the Rust facade in
[`crates/sdk`](../sdk/README.md). [The library guide](../../docs/library.md)
describes the API, ownership, threads and status codes, and
[the decision record](../../docs/decisions/library.md) the names, the
hand-written ABI and versioning. MIT, like the rest of ArcForge's shared code.

## Layout

- `src/types.rs`: the C types (`#[repr(C)]` structs, `#[repr(i32/u32)]`
  enums, opaque handles) and the work behind each function, on references.
  Safe Rust.
- `src/folder.rs` owns the directory index and exposes its immutable metadata
  and UTF-8 slices without copying every name into a second C string table.
- `src/abi.rs`: the exported `extern "C"` functions. The only unsafe code.
- `include/arcforge.h`: written by `cargo xtask library-header` with cbindgen
  from `cbindgen.toml`; `cargo xtask check` fails when it is out of date.
- `build.rs`: the soname `libarcforge.so.0` on Linux and the install name
  `@rpath/libarcforge.0.dylib` on macOS.
- `tests/c/arcforge_test.c`: the C program `cargo xtask verify-library` builds
  against each library package and runs on every release target.

## Unsafe scope

The crate denies `unsafe_code`; `mod abi` alone allows it, with
`unsafe_op_in_unsafe_fn` denied so that each unsafe operation has its own block
and `SAFETY` comment. The workspace prohibition is unchanged for every other
crate. What the module does with unsafe code:

- **Exports.** Each function is `#[unsafe(no_mangle)] extern "C"`. Every name
  starts with `arcforge_`, so none can shadow a symbol of the C runtime or of
  another library.
- **Pointers from the caller.** A handle is NULL or a pointer this library
  returned and has not freed; a string is NULL or NUL-terminated; an array is
  readable for the count passed with it. The functions check for NULL, then make
  a reference or slice that lives only for the call. A string that is not UTF-8
  is refused with `ARCFORGE_STATUS_INVALID_ARGUMENT` on calls returning a
  status. A folder lookup returns the missing ID, zero.
- **Out pointers.** Results are written with `ptr::write` into a pointer that is
  NULL (then skipped) or writable; the types written are plain data.
- **Member buffers.** A read copies only the bytes the core returned after
  its final source check. The count and byte buffer must be disjoint.
  An empty result never dereferences the buffer. An error clears the
  count and leaves the buffer unchanged.
- **Ownership.** Handles are `Box::into_raw` on creation and `Box::from_raw` in
  their one free function, which accepts NULL. Strings handed out point into
  `CString`s that the handle owns, so they live until the handle is freed or, for
  the job's message, until the job's next call. The folder's byte slices are
  borrowed from the immutable index, with explicit lengths and no terminal
  NUL. A zero length has a NULL pointer. The caller must finish all reads
  before freeing the folder, even if it already freed the archive.
- **Cache.** Preparing, reading, clearing or freeing a decoded cache requires
  exclusive access. Copy bytes to the caller only after the read succeeds.
  A miss and a read at EOF both return zero bytes. Check the `hit` flag.
- **Callback.** The progress callback and its `user_data` are wrapped in a type
  marked `Send` and `Sync`, because the header requires them to be usable from
  any thread. The facade's reporter calls them under a lock, one call at a time,
  and never after the operation returns.
- **Unwinding.** Every function that runs work catches a panic with
  `catch_unwind` and returns `ARCFORGE_STATUS_INTERNAL`; nothing unwinds into C.

The input enums (`on_conflict`, `format`, `operation`, `folder platform`) cross the boundary as
`uint32_t` and are converted with a checked match, so an out-of-range value from
C is an error, never an invalid Rust enum.
