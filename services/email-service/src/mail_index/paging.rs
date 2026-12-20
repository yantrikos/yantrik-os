//! How a page of headers is read: list the UIDs first, fetch exactly those, and fail if the server
//! gave less than it listed. A page is what the server listed, or the call fails and nothing moves.

use super::source::Header;

/// One record as the server sent it. `header` is `None` when the record lacks its header block,
/// its internal date or its size: such a record is not a message we can use.
pub struct Fetched {
    pub uid: u32,
    pub header: Option<Header>,
}

/// What a read needs from a server, and nothing more. Tested over a fake; `ImapSource` is the real
/// one. An error from either method is an error: never an empty answer.
pub trait Reader {
    /// Every UID in `first..=last`.
    fn uids_between(&mut self, first: u32, last: u32) -> Result<Vec<u32>, String>;
    /// The records for `first..=last`, which may include ones nobody asked for.
    fn fetch(&mut self, first: u32, last: u32) -> Result<Vec<Fetched>, String>;
}

/// The headers of exactly the listed UIDs, in the order listed. A listed UID with no complete
/// record (expunged between the search and the fetch, or an incomplete record) fails the call, and
/// a record for a UID that was not listed is ignored.
fn read_listed(r: &mut dyn Reader, listed: &[u32]) -> Result<Vec<Header>, String> {
    let (Some(&low), Some(&high)) = (listed.iter().min(), listed.iter().max()) else { return Ok(Vec::new()) };
    let records = r.fetch(low, high)?;
    let mut out = Vec::with_capacity(listed.len());
    for uid in listed {
        match records.iter().find(|f| f.uid == *uid && f.header.is_some()).and_then(|f| f.header.clone()) {
            Some(h) => out.push(h),
            None => return Err("the mailbox changed while a page was being read; it will be read again".to_string()),
        }
    }
    Ok(out)
}

/// The `count` highest UIDs below `uid`, highest first. Empty means the server listed none.
pub fn page_below(r: &mut dyn Reader, uid: u32, count: u32) -> Result<Vec<Header>, String> {
    if uid <= 1 || count == 0 {
        return Ok(Vec::new());
    }
    let mut lower = r.uids_between(1, uid - 1)?;
    lower.retain(|u| *u < uid);
    lower.sort_unstable_by(|a, b| b.cmp(a));
    lower.dedup();
    lower.truncate(count as usize);
    read_listed(r, &lower)
}

/// Every message with a UID in `first..=last`, lowest first.
pub fn page_between(r: &mut dyn Reader, first: u32, last: u32) -> Result<Vec<Header>, String> {
    if first > last {
        return Ok(Vec::new());
    }
    let mut listed = r.uids_between(first, last)?;
    listed.retain(|u| *u >= first && *u <= last);
    listed.sort_unstable();
    listed.dedup();
    read_listed(r, &listed)
}
