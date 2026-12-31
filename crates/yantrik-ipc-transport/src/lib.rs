//! Yantrik IPC Transport — JSON-RPC 2.0 over Unix domain sockets.
//!
//! Provides async server and client for service communication.
//! Services implement [`ServiceHandler`] to dispatch incoming RPC calls.
//! The shell uses [`RpcClient`] to call service methods.
//!
//! Wire format: newline-delimited JSON (one JSON-RPC message per line).

pub mod error_kind;
#[cfg(test)]
mod error_kind_tests;
pub mod protocol;
pub mod server;
pub mod client;
pub mod always_asked;
pub mod make_list;
pub mod own_chats;
#[cfg(test)]
mod always_asked_vectors;
pub mod gate;
pub mod made;
pub mod unasked;
pub mod mind_door;
/// What a mind may call at a door, enforced in front of the service's handler (#411).
pub mod door_methods;
pub mod owner;
#[cfg(all(test, unix))]
mod dead_socket;
/// Whether an accepted peer is the Mind, decided once at accept (#1176).
#[cfg(unix)]
pub mod peer_unit;
pub mod peer_identity;
pub mod identity;
/// A caller's words as one plain line: no control or bidi characters (#614).
pub mod plain_text;
/// Private mode: while it is on, no agent sees or does anything on this desktop.
pub mod privacy;
pub mod private_owner;
#[cfg(test)]
mod private_owner_tests;
// An agent's reach: what a role from the agent catalog may touch (design/desk-and-mind, section 5).
pub mod reach;
pub mod service;
pub mod sync_client;
#[cfg(unix)]
pub mod shell_channel;

pub use error_kind::service_kind;
pub use protocol::{RpcRequest, RpcResponse, RpcError, RPC_PARSE_ERROR, RPC_METHOD_NOT_FOUND, RPC_INTERNAL_ERROR};
pub use server::{PeerCred, RpcServer, ServiceHandler};
pub use client::RpcClient;
pub use sync_client::SyncRpcClient;
