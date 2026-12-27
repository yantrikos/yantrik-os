//! The D-Bus calls of this crate, from threads that block.
//!
//! zbus 6 has no blocking API: a connection is driven by whichever thread is inside
//! [`zbus::block_on`]. Every watcher here is a plain thread that waits on the bus, so this
//! module is the one place that does the blocking; the rest keeps asking in a line what it asked
//! before. It must not be called from a task of an async runtime (`block_on` would wait for the
//! thread it is on), which is what these threads' doc comments already say about blocking.

use std::time::Duration;

use futures_util::StreamExt;
use zbus::zvariant::DynamicType;

/// A connection to a bus. A handle: cloning it opens nothing.
#[derive(Clone)]
pub struct Connection(zbus::Connection);

impl Connection {
    /// The system bus, with calls that wait as long as the daemon takes.
    pub fn system() -> zbus::Result<Self> {
        zbus::block_on(zbus::Connection::system()).map(Self)
    }

    /// The system bus, with calls that give up after `timeout`. zbus waits forever without one,
    /// and a hung daemon would hold whatever thread asked.
    pub fn system_with_timeout(timeout: Duration) -> zbus::Result<Self> {
        zbus::block_on(zbus::connection::Builder::system().method_timeout(timeout).build()).map(Self)
    }

    /// One method call and its reply.
    pub fn call_method<'d, 'p, 'i, 'm, D, P, I, M, B>(
        &self,
        destination: Option<D>,
        path: P,
        interface: Option<I>,
        method_name: M,
        body: &B,
    ) -> zbus::Result<zbus::Message>
    where
        D: TryInto<zbus::names::BusName<'d>>,
        P: TryInto<zbus::ObjectPath<'p>>,
        I: TryInto<zbus::names::InterfaceName<'i>>,
        M: TryInto<zbus::names::MemberName<'m>>,
        D::Error: Into<zbus::Error>,
        P::Error: Into<zbus::Error>,
        I::Error: Into<zbus::Error>,
        M::Error: Into<zbus::Error>,
        B: serde::ser::Serialize + DynamicType,
    {
        zbus::block_on(self.0.call_method(destination, path, interface, method_name, body))
    }

    /// The names on the bus.
    pub fn list_names(&self) -> zbus::Result<Vec<String>> {
        zbus::block_on(async {
            let names = zbus::fdo::DBusProxy::new(&self.0).await?.list_names().await?;
            Ok(names.iter().map(|n| n.as_str().to_string()).collect())
        })
    }

    /// The messages the bus sends for `rule`, in order, until the connection ends.
    pub fn messages(&self, rule: zbus::MatchRule<'_>) -> zbus::Result<Messages> {
        zbus::block_on(zbus::MessageStream::for_match_rule(rule, &self.0, None))
            .map(|s| Messages(Box::pin(s)))
    }

    /// `PropertiesChanged` of one object, until the connection ends.
    pub fn properties_changed(&self, destination: &str, path: &str) -> zbus::Result<Messages> {
        zbus::block_on(async {
            let props = zbus::fdo::PropertiesProxy::builder(&self.0)
                .destination(destination)
                .path(path)
                .build()
                .await?;
            let changes = props.receive_properties_changed().await?;
            Ok(Messages(Box::pin(changes.map(|c| Ok(c.message().clone())))))
        })
    }

    /// Closes the connection at once, whoever else holds it, so that every [`Messages`] on it
    /// ends. The graceful shutdown waits for every other handle to be dropped.
    pub fn close(&self) -> zbus::Result<()> {
        zbus::block_on(self.0.clone().close())
    }
}

/// What a connection sends, one message at a time; ends when the connection does. A message that
/// could not be read comes as an error, which the caller may skip (`flatten`) or end on.
pub struct Messages(std::pin::Pin<Box<dyn futures_util::Stream<Item = zbus::Result<zbus::Message>> + Send>>);

impl Iterator for Messages {
    type Item = zbus::Result<zbus::Message>;

    fn next(&mut self) -> Option<Self::Item> {
        zbus::block_on(self.0.next())
    }
}
