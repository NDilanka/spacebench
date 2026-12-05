//! The handle table: the only global state of the library.
//!
//! The table lock is held only to find, add or remove a slot. A session is then locked on its own,
//! so calls on different handles run in parallel and calls on one handle run one after another.

use std::sync::{Arc, Mutex};

use crate::boundary::lock;
use crate::session::Session;
use crate::{SB_ERR_BAD_HANDLE, SB_ERR_TABLE_FULL, SB_MAX_HANDLES};

struct Slot {
    generation: u32,
    session: Option<Arc<Mutex<Session>>>,
}

struct Table {
    slots: Vec<Slot>,
    free: Vec<usize>,
    live: usize,
}

static TABLE: Mutex<Table> = Mutex::new(Table {
    slots: Vec::new(),
    free: Vec::new(),
    live: 0,
});

/// A handle is the slot index plus one in the low 32 bits and the slot generation in the high
/// 32 bits. The plus one keeps handle 0 invalid.
fn encode(index: usize, generation: u32) -> u64 {
    (u64::from(generation) << 32) | (index as u64 + 1)
}

fn decode(handle: u64) -> Option<(usize, u32)> {
    let low = handle & 0xFFFF_FFFF;
    if low == 0 {
        return None;
    }
    Some(((low - 1) as usize, (handle >> 32) as u32))
}

/// Adds a session and returns its handle, or `SB_ERR_TABLE_FULL` at `SB_MAX_HANDLES` live handles.
pub(crate) fn insert(session: Session) -> Result<u64, i32> {
    let mut table = lock(&TABLE);
    if table.live >= SB_MAX_HANDLES as usize {
        return Err(SB_ERR_TABLE_FULL);
    }
    let session = Arc::new(Mutex::new(session));
    let index = match table.free.pop() {
        Some(index) => {
            table.slots[index].session = Some(session);
            index
        }
        None => {
            table.slots.push(Slot {
                generation: 1,
                session: Some(session),
            });
            table.slots.len() - 1
        }
    };
    table.live += 1;
    let generation = table.slots[index].generation;
    Ok(encode(index, generation))
}

/// The session of a live handle, or `SB_ERR_BAD_HANDLE` for a zero, freed or unknown handle.
pub(crate) fn get(handle: u64) -> Result<Arc<Mutex<Session>>, i32> {
    let (index, generation) = decode(handle).ok_or(SB_ERR_BAD_HANDLE)?;
    let table = lock(&TABLE);
    let session = table
        .slots
        .get(index)
        .filter(|slot| slot.generation == generation)
        .and_then(|slot| slot.session.clone());
    drop(table);
    session.ok_or(SB_ERR_BAD_HANDLE)
}

/// Removes a live handle and returns its session. The slot's generation changes, so the old handle
/// fails from now on.
pub(crate) fn remove(handle: u64) -> Result<Arc<Mutex<Session>>, i32> {
    let (index, generation) = decode(handle).ok_or(SB_ERR_BAD_HANDLE)?;
    let mut table = lock(&TABLE);
    let Some(slot) = table
        .slots
        .get_mut(index)
        .filter(|slot| slot.generation == generation)
    else {
        return Err(SB_ERR_BAD_HANDLE);
    };
    let Some(session) = slot.session.take() else {
        return Err(SB_ERR_BAD_HANDLE);
    };
    slot.generation = slot.generation.wrapping_add(1);
    table.free.push(index);
    table.live -= 1;
    Ok(session)
}
