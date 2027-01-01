//! Darwin filesystem operations. This module has no AppKit dependencies.

use std::ffi::{c_int, c_long, c_uint, c_void};
use std::num::NonZeroU32;
use std::os::fd::{AsFd, AsRawFd};
use std::os::macos::fs::MetadataExt;
use std::ptr::{self, NonNull};
use std::{fs, io};

// Darwin sys/acl.h. The ACL handle belongs to the platform C library.
const ACL_TYPE_EXTENDED: c_int = 0x0000_0100;
const ACL_ALLOW: c_int = 1;
const INHERITED: c_int = 1 << 4;
const FILE_INHERIT: c_int = 1 << 5;
const DIRECTORY_INHERIT: c_int = 1 << 6;
const LIMIT_INHERIT: c_int = 1 << 7;
const ONLY_INHERIT: c_int = 1 << 8;
// Read/list, search, read attributes, read extended attributes, read ACL,
// and synchronize. Treat unknown permissions as potentially modifying.
const READ_ONLY_GRANTS: u64 = (1 << 1) | (1 << 3) | (1 << 7) | (1 << 9) | (1 << 11) | (1 << 20);

// Darwin sys/stat.h: the lock that the user sets, in the Finder or with
// `chflags`, and the one of the system.
const UF_IMMUTABLE: u32 = 0x0000_0002;
const UF_APPEND: u32 = 0x0000_0004;
const SF_IMMUTABLE: u32 = 0x0002_0000;
const SF_APPEND: u32 = 0x0004_0000;

unsafe extern "C" {
    fn fpathconf(fd: c_int, name: c_int) -> c_long;
    fn fchflags(fd: c_int, flags: c_uint) -> c_int;
    fn fgetattrlist(
        fd: c_int,
        attributes: *mut c_void,
        buffer: *mut c_void,
        size: usize,
        options: c_uint,
    ) -> c_int;
    fn acl_init(count: c_int) -> *mut c_void;
    fn acl_get_fd_np(fd: c_int, acl_type: c_int) -> *mut c_void;
    fn acl_set_fd_np(fd: c_int, acl: *mut c_void, acl_type: c_int) -> c_int;
    fn acl_free(acl: *mut c_void) -> c_int;
    fn acl_get_entry(acl: *mut c_void, index: c_int, entry: *mut *mut c_void) -> c_int;
    fn acl_delete_entry(acl: *mut c_void, entry: *mut c_void) -> c_int;
    fn acl_get_flagset_np(entry: *mut c_void, flags: *mut *mut c_void) -> c_int;
    fn acl_clear_flags_np(flags: *mut c_void) -> c_int;
    fn acl_get_flag_np(flags: *mut c_void, flag: c_int) -> c_int;
    fn acl_add_flag_np(flags: *mut c_void, flag: c_int) -> c_int;
    fn acl_delete_flag_np(flags: *mut c_void, flag: c_int) -> c_int;
    fn acl_get_tag_type(entry: *mut c_void, tag: *mut c_int) -> c_int;
    fn acl_get_permset_mask_np(entry: *mut c_void, mask: *mut u64) -> c_int;
}

fn status(value: c_int) -> io::Result<()> {
    if value == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

/// Whether the volume of `file` keeps names that differ only in case apart.
///
/// Darwin answers yes for a file system that does not say, such as a network
/// volume, so the answer holds only for APFS and HFS+.
pub fn case_sensitive(file: &impl AsFd) -> io::Result<bool> {
    // Darwin sys/unistd.h.
    const PC_CASE_SENSITIVE: c_int = 11;
    // SAFETY: The descriptor is borrowed for the call, which takes no
    // pointers.
    match unsafe { fpathconf(file.as_fd().as_raw_fd(), PC_CASE_SENSITIVE) } {
        -1 => Err(io::Error::last_os_error()),
        value => Ok(value == 1),
    }
}

/// Persistent filesystem UUID obtained from the same handle as the item's
/// metadata. Some volumes cannot supply one.
pub fn volume_uuid(file: &impl AsFd) -> io::Result<[u8; 16]> {
    // Darwin sys/attr.h uses five attribute groups. A request for volume
    // attributes must include ATTR_VOL_INFO, which has no output bytes.
    #[repr(C)]
    struct Attributes {
        group_count: u16,
        reserved: u16,
        common: u32,
        volume: u32,
        directory: u32,
        file: u32,
        fork: u32,
    }
    #[repr(C)]
    struct VolumeUuid {
        length: u32,
        uuid: [u8; 16],
    }

    const ATTR_VOL_UUID: u32 = 0x0004_0000;
    const ATTR_VOL_INFO: u32 = 0x8000_0000;
    let mut attributes = Attributes {
        group_count: 5,
        reserved: 0,
        common: 0,
        volume: ATTR_VOL_UUID | ATTR_VOL_INFO,
        directory: 0,
        file: 0,
        fork: 0,
    };
    let mut result = VolumeUuid {
        length: 0,
        uuid: [0; 16],
    };
    let size = size_of::<VolumeUuid>();
    // SAFETY: The descriptor is borrowed for the call. The aligned buffers
    // have the Darwin attribute list layout and room for one UUID and its
    // returned length. The kernel cannot write beyond the passed size.
    status(unsafe {
        fgetattrlist(
            file.as_fd().as_raw_fd(),
            (&raw mut attributes).cast(),
            (&raw mut result).cast(),
            size,
            0,
        )
    })?;
    if result.length as usize != size || result.uuid == [0; 16] {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "the volume supplies no persistent UUID",
        ));
    }
    Ok(result.uuid)
}

/// Whether the volume of `file` stores extended attributes by itself.
///
/// For one that does not, such as exFAT or an SMB share without streams,
/// Darwin keeps them in a `._` file beside the item. `None` when the volume
/// does not say.
pub fn stores_extended_attributes(file: &impl AsFd) -> io::Result<Option<bool>> {
    #[repr(C)]
    struct Attributes {
        group_count: u16,
        reserved: u16,
        common: u32,
        volume: u32,
        directory: u32,
        file: u32,
        fork: u32,
    }
    // Darwin's `vol_capabilities_attr_t`: four sets of flags, then which of
    // them the volume supplies.
    #[repr(C)]
    struct Capabilities {
        length: u32,
        present: [u32; 4],
        valid: [u32; 4],
    }

    // Darwin sys/attr.h.
    const ATTR_VOL_CAPABILITIES: u32 = 0x0002_0000;
    const ATTR_VOL_INFO: u32 = 0x8000_0000;
    const VOL_CAPABILITIES_INTERFACES: usize = 1;
    const VOL_CAP_INT_EXTENDED_ATTR: u32 = 0x0000_4000;
    let mut attributes = Attributes {
        group_count: 5,
        reserved: 0,
        common: 0,
        volume: ATTR_VOL_CAPABILITIES | ATTR_VOL_INFO,
        directory: 0,
        file: 0,
        fork: 0,
    };
    let mut result = Capabilities {
        length: 0,
        present: [0; 4],
        valid: [0; 4],
    };
    let size = size_of::<Capabilities>();
    // SAFETY: The descriptor is borrowed for the call. The aligned buffers
    // have the Darwin attribute list layout and room for the returned length
    // and one set of capabilities. The kernel cannot write beyond the passed
    // size.
    status(unsafe {
        fgetattrlist(
            file.as_fd().as_raw_fd(),
            (&raw mut attributes).cast(),
            (&raw mut result).cast(),
            size,
            0,
        )
    })?;
    if result.length as usize != size
        || result.valid[VOL_CAPABILITIES_INTERFACES] & VOL_CAP_INT_EXTENDED_ATTR == 0
    {
        return Ok(None);
    }
    Ok(Some(
        result.present[VOL_CAPABILITIES_INTERFACES] & VOL_CAP_INT_EXTENDED_ATTR != 0,
    ))
}

/// How many times data was written to `file`, as its volume counts it.
///
/// Darwin documents that an equal count of the same file means identical
/// data. The count moves with every write, also through a memory map and when
/// a program puts the old modification time back, and not with permissions,
/// extended attributes, tags, names or hard links.
///
/// `None` when the volume keeps no count, such as exFAT, NTFS or a network
/// share, and while a program has the file mapped for writing, when Darwin
/// answers zero.
pub fn data_write_count(file: &impl AsFd) -> io::Result<Option<NonZeroU32>> {
    #[repr(C)]
    struct Attributes {
        group_count: u16,
        reserved: u16,
        common: u32,
        volume: u32,
        directory: u32,
        file: u32,
        fork: u32,
    }
    // The set of returned attributes comes first, then the count.
    #[repr(C)]
    struct WriteCount {
        length: u32,
        returned: [u32; 5],
        count: u32,
    }

    // Darwin sys/attr.h.
    const FSOPT_ATTR_CMN_EXTENDED: c_uint = 0x0000_0020;
    const ATTR_CMN_GEN_COUNT: u32 = 0x0008_0000;
    const ATTR_CMN_RETURNED_ATTRS: u32 = 0x8000_0000;
    let mut attributes = Attributes {
        group_count: 5,
        reserved: 0,
        common: ATTR_CMN_GEN_COUNT | ATTR_CMN_RETURNED_ATTRS,
        volume: 0,
        directory: 0,
        file: 0,
        fork: 0,
    };
    let mut result = WriteCount {
        length: 0,
        returned: [0; 5],
        count: 0,
    };
    let size = size_of::<WriteCount>();
    // SAFETY: The descriptor is borrowed for the call. The aligned buffers
    // have the Darwin attribute list layout and room for the returned length,
    // one attribute set and one count. The kernel cannot write beyond the
    // passed size.
    status(unsafe {
        fgetattrlist(
            file.as_fd().as_raw_fd(),
            (&raw mut attributes).cast(),
            (&raw mut result).cast(),
            size,
            FSOPT_ATTR_CMN_EXTENDED,
        )
    })?;
    if result.length as usize != size || result.returned[0] & ATTR_CMN_GEN_COUNT == 0 {
        return Ok(None);
    }
    Ok(NonZeroU32::new(result.count))
}

/// Whether the item `metadata` is of cannot be removed or renamed, or a
/// folder cannot lose an item, whatever its permissions say.
pub fn is_locked(metadata: &fs::Metadata) -> bool {
    metadata.st_flags() & (UF_IMMUTABLE | UF_APPEND | SF_IMMUTABLE | SF_APPEND) != 0
}

/// Take the user's lock off `file`, when it has one.
pub fn unlock(file: &fs::File) -> io::Result<()> {
    let flags = file.metadata()?.st_flags();
    let unlocked = flags & !(UF_IMMUTABLE | UF_APPEND);
    if flags == unlocked {
        return Ok(());
    }
    // SAFETY: The fd remains open through the call, which takes plain values.
    status(unsafe { fchflags(file.as_raw_fd(), unlocked) })
}

struct Acl(NonNull<c_void>);

impl Acl {
    fn read(file: &impl AsFd) -> io::Result<Option<Self>> {
        // SAFETY: The fd remains open through the call. A non-null result
        // belongs to the caller and is released by Drop.
        let result = unsafe { acl_get_fd_np(file.as_fd().as_raw_fd(), ACL_TYPE_EXTENDED) };
        match NonNull::new(result) {
            Some(acl) => Ok(Some(Self(acl))),
            None => {
                let error = io::Error::last_os_error();
                if error.kind() == io::ErrorKind::NotFound {
                    Ok(None)
                } else {
                    Err(error)
                }
            }
        }
    }

    fn write(&self, file: &impl AsFd) -> io::Result<()> {
        // SAFETY: The fd and the owned native ACL stay live for the call.
        status(unsafe {
            acl_set_fd_np(file.as_fd().as_raw_fd(), self.0.as_ptr(), ACL_TYPE_EXTENDED)
        })
    }

    fn entry(&self, index: c_int) -> io::Result<Option<NonNull<c_void>>> {
        let mut entry = ptr::null_mut();
        // SAFETY: The ACL is owned and the output pointer is writable.
        match status(unsafe { acl_get_entry(self.0.as_ptr(), index, &mut entry) }) {
            Ok(()) => NonNull::new(entry)
                .map(Some)
                .ok_or_else(|| io::Error::other("Darwin returned an empty ACL entry pointer")),
            // With a valid ACL and a nonnegative index, EINVAL means that the
            // index is past the end. Darwin returns 0 for a found entry.
            Err(error) if error.kind() == io::ErrorKind::InvalidInput => Ok(None),
            Err(error) => Err(error),
        }
    }
}

impl Drop for Acl {
    fn drop(&mut self) {
        // SAFETY: Drop releases the ACL once, after its final use.
        unsafe { acl_free(self.0.as_ptr()) };
    }
}

fn flags_for(acl_or_entry: NonNull<c_void>) -> io::Result<NonNull<c_void>> {
    let mut flags = ptr::null_mut();
    // SAFETY: Callers pass a live ACL pointer or entry. `flags` is a writable
    // output pointer and the returned flags borrow that object.
    status(unsafe { acl_get_flagset_np(acl_or_entry.as_ptr(), &mut flags) })?;
    NonNull::new(flags).ok_or_else(|| io::Error::other("Darwin returned an empty ACL flag pointer"))
}

fn has_flag(flags: NonNull<c_void>, flag: c_int) -> io::Result<bool> {
    // SAFETY: The flags still belong to a live ACL entry and the flag is
    // one of Darwin's supported constants.
    match unsafe { acl_get_flag_np(flags.as_ptr(), flag) } {
        0 => Ok(false),
        1 => Ok(true),
        _ => Err(io::Error::last_os_error()),
    }
}

/// Remove ACL entries from an opened private staging object.
pub fn clear_staging_acl(file: &impl AsFd) -> io::Result<()> {
    // SAFETY: A count of zero requests an empty Darwin ACL.
    let acl = Acl(NonNull::new(unsafe { acl_init(0) }).ok_or_else(io::Error::last_os_error)?);
    match acl.write(file) {
        Err(error) if error.kind() == io::ErrorKind::Unsupported => Ok(()),
        result => result,
    }
}

/// Whether the opened object has an extended ACL entry.
pub fn has_extended_acl(file: &impl AsFd) -> io::Result<bool> {
    match Acl::read(file) {
        Ok(Some(acl)) => Ok(acl.entry(0)?.is_some()),
        Ok(None) => Ok(false),
        Err(error) if error.kind() == io::ErrorKind::Unsupported => Ok(false),
        Err(error) => Err(error),
    }
}

/// Whether an ACL grant can change this folder or a new child directory.
/// Treat non-read grants as shared regardless of the named principal.
pub fn directory_has_mutating_grants(directory: &impl AsFd) -> io::Result<bool> {
    has_mutating_grants(directory, true)
}

/// Whether a newly created child directory can inherit a write grant.
pub fn directory_inherits_mutating_grants(directory: &impl AsFd) -> io::Result<bool> {
    has_mutating_grants(directory, false)
}

fn has_mutating_grants(directory: &impl AsFd, include_current: bool) -> io::Result<bool> {
    let Some(acl) = Acl::read(directory)? else {
        return Ok(false);
    };
    for index in 0.. {
        let Some(entry) = acl.entry(index)? else {
            break;
        };
        let mut tag = 0;
        let mut rights = 0;
        // SAFETY: The entry is live and both output values have the SDK's
        // required type and alignment.
        status(unsafe { acl_get_tag_type(entry.as_ptr(), &mut tag) })?;
        if tag == ACL_ALLOW {
            let flags = flags_for(entry)?;
            let effective_here = include_current && !has_flag(flags, ONLY_INHERIT)?;
            if !effective_here && !has_flag(flags, DIRECTORY_INHERIT)? {
                continue;
            }
            status(unsafe { acl_get_permset_mask_np(entry.as_ptr(), &mut rights) })?;
            if rights & !READ_ONLY_GRANTS != 0 {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

/// An owned snapshot of the ACL that Darwin would give a new child.
pub struct InheritedAcl(Acl);

impl InheritedAcl {
    pub fn apply(&self, output: &impl AsFd) -> io::Result<()> {
        self.0.write(output)
    }
}

/// Compute the destination parent's normal Darwin inheritance for a new child.
pub fn inherited_acl(parent: &impl AsFd, directory: bool) -> io::Result<Option<InheritedAcl>> {
    let acl = match Acl::read(parent) {
        Ok(Some(acl)) => acl,
        Ok(None) => return Ok(None),
        Err(error) if error.kind() == io::ErrorKind::Unsupported => return Ok(None),
        Err(error) => return Err(error),
    };
    let inherit = if directory {
        DIRECTORY_INHERIT
    } else {
        FILE_INHERIT
    };
    let mut index = 0;
    while let Some(entry) = acl.entry(index)? {
        let flags = flags_for(entry)?;
        if !has_flag(flags, inherit)? {
            // SAFETY: The entry belongs to this ACL. It and its flags are
            // unused after deletion. The next entry moves into this slot.
            status(unsafe { acl_delete_entry(acl.0.as_ptr(), entry.as_ptr()) })?;
            continue;
        }
        // SAFETY: The flags borrow this live entry and each constant is an
        // allowed ACL flag. These edits do not consume or move the entry.
        status(unsafe { acl_add_flag_np(flags.as_ptr(), INHERITED) })?;
        status(unsafe { acl_delete_flag_np(flags.as_ptr(), ONLY_INHERIT) })?;
        if !directory || has_flag(flags, LIMIT_INHERIT)? {
            for flag in [FILE_INHERIT, DIRECTORY_INHERIT, LIMIT_INHERIT] {
                status(unsafe { acl_delete_flag_np(flags.as_ptr(), flag) })?;
            }
        }
        index += 1;
    }
    if index == 0 {
        return Ok(None);
    }
    // A normal creation inherits entries, not the container ACL's flags.
    let flags = flags_for(acl.0)?;
    // SAFETY: The flags still belong to the live, owned ACL.
    status(unsafe { acl_clear_flags_np(flags.as_ptr()) })?;
    Ok(Some(InheritedAcl(acl)))
}
