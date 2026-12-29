//! The real transport: ureq as [`crate::upstream::Http`] sends, with the same limits and redirects refused. The one place the native
//! key is used, and only in a header.

use std::time::Duration;

use super::{Raw, Wire};
use crate::upstream::Unreachable;

/// The one place the API's version is named.
pub(crate) const VERSION: &str = "1999-01-01";

#[derive(Default)]
pub(crate) struct Ureq;

impl Wire for Ureq {
    fn post(&self, url: &str, headers: &[(&str, String)], body: &[u8]) -> Result<Raw, Unreachable> {
        let cut = crate::interrupt::sockets();
        let stopped = || Unreachable { code: "cancelled", message: "The call was stopped.".into() };
        if cut.is_cut() {
            return Err(stopped());
        }
        let config = ureq::config::Config::builder()
            .timeout_resolve(Some(Duration::from_secs(3)))
            .timeout_connect(Some(Duration::from_secs(3)))
            .timeout_recv_response(Some(Duration::from_secs(600)))
            .timeout_recv_body(Some(Duration::from_secs(600)))
            .http_status_as_error(false)
            .max_redirects(0)
            .max_idle_connections(0)
            .build();
        let upstream_cut = crate::interrupt::upstream_flag();
        let agent = yantrik_ml::interruptible_http(config, &upstream_cut);
        let mut req = agent.post(url).header("Content-Type", "application/json");
        for (name, value) in headers {
            req = req.header(*name, value.as_str());
        }
        let r = req.send(body).map_err(|_| {
            if cut.is_cut() {
                stopped()
            } else {
                // The host only, as every other send names it: never a part of the address's sign-in details.
                Unreachable { code: "unreachable", message: format!("Could not reach {}.", crate::upstream::shown(url)) }
            }
        })?;
        let status = r.status().as_u16();
        let headers = r.headers().iter().filter_map(|(k, v)| Some((k.as_str().to_string(), v.to_str().ok()?.to_string()))).collect();
        Ok(Raw { status, headers, body: Box::new(r.into_body().into_reader()) })
    }
}
