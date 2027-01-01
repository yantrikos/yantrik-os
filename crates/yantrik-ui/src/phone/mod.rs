//! The person's phone (#2211, step 1): ask Yantrik Mind from Telegram, and read the answer there.
//!
//! - [`link`]: which chat is the person's, and the code that says so once;
//! - [`door`]: the bot's key, the linking and the poller, for Settings, "Phone" (`wire::phone`);
//! - [`apps`]: the apps it may ask about, started before it is asked;
//! - [`lock`]: what of it the phone may ask about while the screen is locked;
//! - [`chat`]: the chat the Mind has with the phone, and what of its answers may leave the machine.
//!
//! What a message from a channel becomes is in `channels`. That a turn from a phone only reads is
//! not decided here: its token says that it is a phone's, and every door holds it to that
//! (`yantrik_ipc_transport::gate::reads_for_a_phone`, `talk_request::hold`).

pub mod apps;
pub mod chat;
pub mod door;
pub mod link;
pub mod lock;
