//! A direct reader lives until either its file handle closes or the
//! mount changes providers. An idle handle must not pin an obsolete
//! provider, its entire listing and the underlying descriptors.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, Weak};

use super::{Errno, PositionedMember};

#[derive(Default)]
pub(super) struct Readers {
    next: u64,
    live: HashMap<u64, Arc<PositionedMember>>,
}

pub(super) struct Direct {
    owner: Weak<Mutex<Readers>>,
    id: u64,
    pub(super) member: Weak<PositionedMember>,
}

impl Direct {
    pub(super) fn current(&self, owner: &Arc<Mutex<Readers>>) -> Option<Arc<PositionedMember>> {
        // Another file closing on a different thread can temporarily
        // keep the previous table alive after a successful move.
        if !self.owner.ptr_eq(&Arc::downgrade(owner)) {
            return None;
        }
        self.member.upgrade()
    }

    pub(super) fn register(
        owner: &Arc<Mutex<Readers>>,
        member: PositionedMember,
    ) -> Result<Self, Errno> {
        let mut table = owner.lock().map_err(|_| Errno::EIO)?;
        let id = table.next;
        table.next = id.checked_add(1).ok_or(Errno::EIO)?;
        let reader = Arc::new(member);
        let slot = Self {
            owner: Arc::downgrade(owner),
            id,
            member: Arc::downgrade(&reader),
        };
        table.live.insert(id, reader);
        Ok(slot)
    }
}

impl Drop for Direct {
    fn drop(&mut self) {
        if let Some(owner) = self.owner.upgrade() {
            let removed = owner
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .live
                .remove(&self.id);
            drop(removed);
        }
    }
}
