//! Guest-side support for DSP plugins.
//!
//! A DSP plugin must not allocate from a general-purpose allocator while it
//! processes, and the host asks the plugin's allocator for memory on every
//! call. This crate holds what answers that: the block arena, in [`arena`].
//! A plugin that depends on this crate has the arena as its allocator.
//!
//! It is the start of the support library "Plugin SDK Design" describes, and
//! holds the arena and nothing else. It is also the one place in this
//! repository, outside the bindings `wit-bindgen` generates, with `unsafe`
//! code: an allocator cannot be written without it.

pub mod arena;

pub use arena::{BlockArena, Counters};

/// The allocator of a plugin that uses this crate. On WebAssembly it is the
/// global allocator; elsewhere it is an ordinary value, which is what lets
/// the arena's own tests run natively and under Miri.
#[cfg_attr(target_arch = "wasm32", global_allocator)]
static ARENA: BlockArena = BlockArena::new();

/// Reserves the plugin's block arena. Called from `prepare`, with room for
/// what the host places in the plugin's memory for one call: the block, and
/// the parameter changes that come with it. A second call does nothing: the
/// arena keeps the size it was first given.
pub fn reserve_block_arena(bytes: usize) {
    ARENA.reserve(bytes);
}

/// The counters of the plugin's allocator: how many requests the arena
/// served and how many fell to the general-purpose allocator.
pub fn allocation_counters() -> Counters {
    ARENA.counters()
}
