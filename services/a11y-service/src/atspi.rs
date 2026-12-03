//! Reading a foreign window without looking at it.
//!
//! GTK, Qt, Chromium and Firefox all publish their entire widget tree over D-Bus, because screen
//! readers need it. Nobody has to ask them to: the toolkit's accessibility bridge does it, and it
//! has been there for twenty years.
//!
//! That is semantic eyesight for other people's software, free, with no GPU and no model. It
//! makes the rule I wrote earlier — *semantic for ours, visual for theirs* — too pessimistic.
//! Most of theirs is semantic too. Vision belongs third, after `app.describe` for our own windows
//! and after this for everyone else's.
//!
//! # The protocol, in the small
//!
//! AT-SPI is plain D-Bus on a bus of its own. The session bus knows where:
//! `org.a11y.Bus.GetAddress` at `/org/a11y/bus` hands back an address, and everything else lives
//! there. An object is a `(bus_name, object_path)` pair — the `(so)` signature that appears all
//! over this file — and the tree hangs off the registry's root.
//!
//! Written against `zbus` directly rather than the `atspi` crate: zbus is already a workspace
//! dependency for the system bus, the surface used here is four methods and three properties, and
//! a crate that pins its own zbus version is a conflict waiting to happen for that.
//!
//! # What it deliberately does not return
//!
//! The raw tree is mostly scaffolding. A zenity dialog with two fields nests six unnamed panels
//! before reaching anything a person would mention. Sending that to a model is the same mistake
//! as sending a screenshot: a lot of bytes that have to be read to find out they said nothing.
//!
//! So the walk flattens, and keeps only nodes that carry a name, some text, or an action. What
//! comes back is what someone would say if you asked them what was on screen.

use std::collections::HashMap;

use serde::Serialize;
use zbus::proxy::{CacheProperties, ProxyImpl};
use zbus::zvariant::ObjectPath;
use zbus::{proxy, Connection};

use crate::handles::{self, Reference};
use crate::describing::{must_stop, other_connections, own_windows, text_withheld, walkable, Tally};
use crate::limits;
use crate::listing::{list_apps, heard_whole, windows_kept, Heard, Listing, Plan, APP_LIMIT, LISTING_LIMIT};
use crate::typing::UNKNOWN_ROLE;
use crate::signals::{is_root, BUS, OBJECT_EVENTS, REGISTRY, WINDOW_EVENTS};

/// How deep to walk. Toolkit trees nest hard; past this the content is layout, not meaning.
const MAX_DEPTH: usize = 12;

/// Ceiling on nodes reported for one window.
const MAX_ELEMENTS: usize = 120;

/// Ceiling on nodes *visited*, including the scaffolding that is thrown away. A pathological tree
/// must not be able to hold the service for minutes.
const MAX_VISITS: usize = 3000;

/// Text longer than this is a document, not a label.
const MAX_TEXT: usize = 400;

/// Messages the connection may hold for a reader of everything that arrives on it. The reader
/// does nothing but sort, so a full queue means the machine is starved; a deep one rides out a
/// page load without the watcher's own questions waiting behind a backlog (#1257 review, N9).
const QUEUED: usize = 4096;

#[proxy(interface = "org.a11y.Bus", default_service = "org.a11y.Bus", default_path = "/org/a11y/bus")]
trait A11yBus {
    fn get_address(&self) -> zbus::Result<String>;
}

#[proxy(interface = "org.a11y.atspi.Accessible", assume_defaults = false)]
trait Accessible {
    fn get_children(&self) -> zbus::Result<Vec<Reference>>;
    fn get_role_name(&self) -> zbus::Result<String>;
    /// The interfaces the object implements, by their D-Bus names.
    fn get_interfaces(&self) -> zbus::Result<Vec<String>>;
    /// The object's states as a bit set, low word first.
    fn get_state(&self) -> zbus::Result<Vec<u32>>;
    #[zbus(property)]
    fn parent(&self) -> zbus::Result<Reference>;
    #[zbus(property)]
    fn name(&self) -> zbus::Result<String>;
    #[zbus(property)]
    fn description(&self) -> zbus::Result<String>;
    #[zbus(property)]
    fn child_count(&self) -> zbus::Result<i32>;
}

#[proxy(interface = "org.a11y.atspi.Text", assume_defaults = false)]
trait Text {
    fn get_text(&self, start: i32, end: i32) -> zbus::Result<String>;
    #[zbus(property)]
    fn character_count(&self) -> zbus::Result<i32>;
}

#[proxy(interface = "org.a11y.atspi.Action", assume_defaults = false)]
trait Action {
    fn get_actions(&self) -> zbus::Result<Vec<(String, String, String)>>;
    fn do_action(&self, index: i32) -> zbus::Result<bool>;
}

/// One window a person is looking at: the model's own type, so a listing and an event say the
/// same thing about the same window.
pub use crate::screen::WindowInfo as Window;

/// One thing inside a window that a person would mention.
#[derive(Debug, Clone, Serialize)]
pub struct Element {
    pub role: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub text: String,
    /// What this element can be asked to do, if anything. The presence of `press` here is why a
    /// button in a foreign app can be pressed without a synthetic mouse.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub actions: Vec<String>,
    pub id: String,
}

/// A connection to the accessibility bus.
pub struct Atspi {
    conn: Connection,
    /// Handed-out ids, so a caller can name an element without being able to invent one. Shared
    /// with the watcher, so a window has one handle whoever saw it first.
    handles: handles::Shared,
}

impl Atspi {
    /// Find the accessibility bus and connect to it.
    ///
    /// Two ways it is normally absent, and they mean different things: no session bus at all (a
    /// headless box, a service started outside the user's session), or a session bus with no
    /// `org.a11y.Bus` on it (accessibility never started). Both are reported as themselves rather
    /// than as one vague failure, because the fix differs.
    pub async fn connect(handles: handles::Shared) -> Result<Self, String> {
        let session = Connection::session()
            .await
            .map_err(|e| format!("no session bus, so no accessibility bus either: {e}"))?;
        let locator = A11yBusProxy::new(&session)
            .await
            .map_err(|e| format!("cannot reach org.a11y.Bus: {e}"))?;
        let address = locator.get_address().await.map_err(|e| {
            format!("the session bus has no accessibility bus running ({e}); \
                     start at-spi-bus-launcher, or set GTK_MODULES=gail:atk-bridge for apps")
        })?;

        let conn = zbus::connection::Builder::address(address.as_str())
            .map_err(|e| format!("accessibility bus address {address:?} is not usable: {e}"))?
            .max_queued(QUEUED)
            .build()
            .await
            .map_err(|e| format!("cannot connect to the accessibility bus: {e}"))?;

        Ok(Self { conn, handles })
    }

    /// The connection itself, for the watcher's signal subscription.
    pub fn connection(&self) -> &Connection {
        &self.conn
    }

    /// A proxy for one object that reads each property when asked and keeps none. zbus's default
    /// caches lazily, which on a proxy made for one question turns a single property read into
    /// three round trips (a match rule added, every property fetched, the rule removed) and
    /// fetches descriptions and help texts nobody asked for (#1257 review, M4).
    async fn proxy<P>(&self, r: &Reference) -> Result<P, String>
    where
        P: ProxyImpl<'static> + From<zbus::Proxy<'static>>,
    {
        P::builder(&self.conn)
            .destination(r.0.clone())
            .and_then(|b| b.path(r.1.clone()))
            .map_err(|e| e.to_string())?
            .cache_properties(CacheProperties::No)
            .build()
            .await
            .map_err(|e| e.to_string())
    }

    async fn accessible(&self, r: &Reference) -> Result<AccessibleProxy<'_>, String> {
        self.proxy(r).await
    }

    fn hand_out(&self, r: Reference) -> String {
        handles::hand_out(&self.handles, r)
    }

    pub fn resolve(&self, id: &str) -> Option<Reference> {
        handles::resolve(&self.handles, id)
    }

    /// Every top-level window currently published.
    ///
    /// The registry's root has one child per application; each application's children are its
    /// windows. Applications are asked together, and those `skip` names are not asked: see
    /// `listing`. Anything that fails to answer is not reported as gone: an app that is shutting
    /// down mid-walk is normal, not news.
    pub async fn windows(&self, plan: &Plan, skip: impl Fn(&str) -> bool) -> Result<Listing, String> {
        let root: Reference = (
            "org.a11y.atspi.Registry".to_string(),
            ObjectPath::try_from("/org/a11y/atspi/accessible/root")
                .map_err(|e| e.to_string())?
                .into(),
        );

        let registry = async { self.accessible(&root).await?.get_children().await.map_err(|e| e.to_string()) };
        let apps = tokio::time::timeout(APP_LIMIT, registry)
            .await
            .map_err(|_| "the accessibility registry did not answer in time".to_string())??;

        Ok(list_apps(apps, plan, skip, |app| async move { self.windows_of(&app).await }, LISTING_LIMIT).await)
    }

    /// The windows of one application, and whether that is all of them. An application that fails
    /// to answer is not reported as gone: one that is shutting down mid-walk is normal, not
    /// news. But the model is not told it was heard whole either: its children past what the
    /// model keeps, a list of children it would not give, or a window it could not be asked
    /// about make it heard in part (#1257 round 6, H2).
    async fn windows_of(&self, app_ref: &Reference) -> Heard {
        let mut heard = Heard { windows: Vec::new(), whole: false };
        let Ok(app) = self.accessible(app_ref).await else { return heard };
        let (app_name, pid, children) = tokio::join!(app.name(), self.pid_of(&app_ref.0), app.get_children());
        let app_name = app_name.unwrap_or_default();
        let Ok(children) = children else { return heard };
        let read = children.len();
        // A window is the application's own: a reference onto another connection is not listed,
        // and the application is heard in part (review of #1513, H3).
        let (children, foreign) = own_windows(&app_ref.0, children);
        let mut windows_failed = foreign > 0;
        // Only as many as the model would keep: a program announcing thousands is not walked.
        for win_ref in windows_kept(children) {
            match self.window_at(&win_ref, &app_name, pid).await {
                Some(window) => heard.windows.push((win_ref, window)),
                None => windows_failed = true,
            }
        }
        heard.whole = heard_whole(Some(read), windows_failed);
        heard
    }

    /// One window, from its own reference: what the watcher asks when a window announces itself.
    /// `None` when it has already gone, which for a window that just flashed past is normal, and
    /// when it is not a window at all: a window is a child of its application's root, on its own
    /// connection, and anything else that announces itself as one is not learned as one.
    pub async fn window(&self, win_ref: &Reference) -> Option<Window> {
        let parent = self.accessible(win_ref).await.ok()?.parent().await.ok()?;
        if parent.0 != win_ref.0 || !is_root(parent.1.as_str()) {
            return None;
        }
        let app = self.accessible(&parent).await.ok()?;
        let (app_name, pid, window) = tokio::join!(app.name(), self.pid_of(&win_ref.0), self.window_at(win_ref, "", 0));
        window.map(|window| Window { app: limits::name(&app_name.unwrap_or_default()), pid, ..window })
    }

    async fn window_at(&self, win_ref: &Reference, app_name: &str, pid: u32) -> Option<Window> {
        let win = self.accessible(win_ref).await.ok()?;
        let (role, title) = tokio::join!(win.get_role_name(), win.name());
        let role = role.unwrap_or_else(|_| "window".into());
        let title = title.unwrap_or_default();
        let id = self.hand_out(win_ref.clone());
        Some(Window { app: limits::name(app_name), title: limits::name(&title), role: limits::role(&role), pid, id })
    }

    /// Ask the bus to deliver the three kinds of signal the watcher reads, and nothing else:
    /// window events, object events, and the bus's own word on who left. A rule that asked for
    /// every signal would also bring whatever any other listener had registered for.
    pub async fn subscribe(&self) -> Result<(), String> {
        let signal = || zbus::MatchRule::builder().msg_type(zbus::message::Type::Signal);
        let rules = [
            signal().interface(WINDOW_EVENTS).map(|b| b.build()),
            signal().interface(OBJECT_EVENTS).map(|b| b.build()),
            signal().sender(BUS).and_then(|b| b.member("NameOwnerChanged")).map(|b| b.build()),
        ];
        let bus = zbus::fdo::DBusProxy::new(&self.conn).await.map_err(|e| e.to_string())?;
        for rule in rules {
            bus.add_match_rule(rule.map_err(|e| e.to_string())?).await.map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    /// The connection that is the registry now. Only it is believed about applications coming
    /// and going.
    pub async fn registry_owner(&self) -> Option<String> {
        let bus = zbus::fdo::DBusProxy::new(&self.conn).await.ok()?;
        let name = zbus::names::BusName::try_from(REGISTRY).ok()?;
        bus.get_name_owner(name).await.ok().map(|owner| owner.to_string())
    }

    /// The process behind a connection, or 0 when the bus will not say.
    ///
    /// `zbus::fdo::DBusProxy` rather than a hand-rolled one: the method is
    /// `GetConnectionUnixProcessID`, and zbus's name derivation turns a Rust
    /// `get_connection_unix_process_id` into `...ProcessId`. Spelled wrong the call fails, and
    /// a swallowed failure here reads as "pid 0" on every window.
    async fn pid_of(&self, bus_name: &str) -> u32 {
        let Ok(bus) = zbus::fdo::DBusProxy::new(&self.conn).await else { return 0 };
        let Ok(name) = zbus::names::BusName::try_from(bus_name) else { return 0 };
        match bus.get_connection_unix_process_id(name).await {
            Ok(pid) => pid,
            Err(e) => {
                // Reported rather than silently zero. An application that cannot be attributed
                // is still worth listing, but nobody should read a 0 as a fact.
                tracing::debug!(bus_name, error = %e, "no pid for connection");
                0
            }
        }
    }

    /// An object's role and name: what a focus event needs to say where the focus went.
    pub async fn role_and_name(&self, r: &Reference) -> Option<(String, String)> {
        let acc = self.accessible(r).await.ok()?;
        let (role, name) = tokio::join!(acc.get_role_name(), acc.name());
        Some((limits::role(&role.ok()?), limits::name(&name.unwrap_or_default())))
    }

    /// An object's name alone: a window's new title.
    pub async fn name_of(&self, r: &Reference) -> Option<String> {
        self.accessible(r).await.ok()?.name().await.ok().map(|name| limits::name(&name))
    }

    /// Whether a window says it is the active one.
    pub async fn is_active(&self, r: &Reference) -> bool {
        /// `ATSPI_STATE_ACTIVE` is state 1, so bit 1 of the low word.
        const ACTIVE: u32 = 1 << 1;
        let Ok(acc) = self.accessible(r).await else { return false };
        acc.get_state().await.is_ok_and(|words| words.first().is_some_and(|low| low & ACTIVE != 0))
    }

    /// Ask the registry to have applications announce one kind of event. Applications emit only
    /// what some listener registered for; the registry forgets a listener when it leaves the bus.
    pub async fn register(&self, event: &str) -> zbus::Result<()> {
        self.conn
            .call_method(
                Some("org.a11y.atspi.Registry"),
                "/org/a11y/atspi/registry",
                Some("org.a11y.atspi.Registry"),
                "RegisterEvent",
                &(event, Vec::<&str>::new()),
            )
            .await
            .map(|_| ())
    }

    /// The object one level up, for finding the window an element is in.
    pub async fn parent_of(&self, r: &Reference) -> Option<Reference> {
        self.accessible(r).await.ok()?.parent().await.ok()
    }

    /// What is in one window, flattened to the parts worth mentioning.
    pub async fn describe(&self, id: &str) -> Result<(String, Vec<Element>, Tally), String> {
        let root = self
            .resolve(id)
            .ok_or_else(|| format!("no window called `{id}`; call a11y.windows first"))?;

        let mut elements = Vec::new();
        let mut visits = 0usize;
        let mut tally = Tally::default();
        self.walk(&root, &mut elements, &mut visits, &mut tally).await;

        let summary = summarise(&elements);
        Ok((summary, elements, tally))
    }

    /// Depth-first, keeping only what carries meaning.
    ///
    /// Written as an explicit stack rather than recursion because an async fn cannot call itself
    /// without boxing, and a tree this shape would box on every node.
    async fn walk(
        &self,
        root: &Reference,
        out: &mut Vec<Element>,
        visits: &mut usize,
        tally: &mut Tally,
    ) {
        let mut stack: Vec<(Reference, usize)> = vec![(root.clone(), 0)];
        // The root's process, asked for only if a node names another connection.
        let mut root_pid: Option<u32> = None;

        while let Some((node, depth)) = stack.pop() {
            *visits += 1;
            if must_stop(*visits, out.len(), MAX_VISITS, MAX_ELEMENTS) {
                tally.stopped = true;
                return;
            }
            let Ok(acc) = self.accessible(&node).await else { continue };

            // The node's own four answers are asked for together: the application still answers
            // them in turn, but nobody waits a round trip between them.
            let deeper = depth < MAX_DEPTH;
            let (role, name, interfaces, children) =
                tokio::join!(acc.get_role_name(), acc.name(), acc.get_interfaces(), async { if deeper { acc.get_children().await.ok() } else { None } });
            // A role that could not be learned is "unknown", as the watcher has it: not knowing is
            // not a reason to read the text.
            let role = role.map_or_else(|_| UNKNOWN_ROLE.to_string(), |r| limits::role(&r));
            let name = limits::name(&name.unwrap_or_default());
            // Text and actions are asked only of a node that says it has them. Most nodes have
            // neither, and a toolkit asked for the text of a button logs the question as a
            // fault of its own. A node that will not say what it implements is asked for both.
            let has = |interface: &str| interfaces.as_ref().map_or(true, |list| list.iter().any(|i| i == interface));
            // The role is known before the text is asked for, and a secret field's text is never
            // asked for at all: not the dots, and not how many there are.
            let withheld = text_withheld(&role);
            let (text, actions) = tokio::join!(
                async {
                    if withheld || !has("org.a11y.atspi.Text") {
                        (String::new(), false)
                    } else {
                        self.text_of(&node).await
                    }
                },
                async { if has("org.a11y.atspi.Action") { self.actions_of(&node).await } else { Vec::new() } }
            );

            let (text, shortened) = text;
            tally.text_cut |= shortened;
            if withheld && has("org.a11y.atspi.Text") {
                tally.secrets_left_out += 1;
            }

            // The filter that makes this readable. A panel with no name, no text and nothing to
            // do is scaffolding — six of them stack up before a zenity dialog reaches its first
            // label — and passing scaffolding to a model is the screenshot problem again.
            let worth_saying =
                !name.is_empty() || !text.is_empty() || !actions.is_empty();

            if worth_saying {
                let id = self.hand_out(node.clone());
                out.push(Element { role, name, text, actions, id });
            }

            if let Some(children) = children {
                // Another connection's object is followed only when its process is the root's
                // own; what is left out makes the tree a cut one.
                let others = other_connections(&root.0, &children);
                let mut pids = HashMap::new();
                if !others.is_empty() {
                    if root_pid.is_none() {
                        root_pid = Some(self.pid_of(&root.0).await);
                    }
                    for conn in others {
                        let pid = self.pid_of(&conn).await;
                        pids.insert(conn, pid);
                    }
                }
                let (children, skipped) = walkable(&root.0, root_pid.unwrap_or(0), children, &pids);
                tally.stopped |= skipped > 0;
                // Reversed, so popping the stack yields the tree in reading order.
                for child in children.into_iter().rev() {
                    stack.push((child, depth + 1));
                }
            }
        }
    }

    /// An element's text, and whether it was longer than the ceiling.
    async fn text_of(&self, r: &Reference) -> (String, bool) {
        let Ok(proxy) = self.proxy::<TextProxy>(r).await else { return (String::new(), false) };
        let Ok(count) = proxy.character_count().await else { return (String::new(), false) };
        if count <= 0 {
            return (String::new(), false);
        }
        let text = proxy
            .get_text(0, count.min(MAX_TEXT as i32))
            .await
            .unwrap_or_default()
            .chars()
            .take(MAX_TEXT)
            .collect();
        (text, count > MAX_TEXT as i32)
    }

    async fn actions_of(&self, r: &Reference) -> Vec<String> {
        let Ok(proxy) = self.proxy::<ActionProxy>(r).await else { return Vec::new() };
        proxy
            .get_actions()
            .await
            .unwrap_or_default()
            .into_iter()
            .map(|(name, _description, _keybinding)| name)
            .take(4)
            .collect()
    }

    /// Do one of the things an element said it could do.
    ///
    /// This is the payoff. A button in a foreign application can be pressed by name, through the
    /// same interface a screen reader uses — no synthetic pointer, no guessing at coordinates,
    /// and it works on a window that is not even on top.
    pub async fn act(&self, element: &str, action: &str) -> Result<String, String> {
        let r = self
            .resolve(element)
            .ok_or_else(|| format!("no element called `{element}`; call a11y.describe first"))?;

        let proxy = self.proxy::<ActionProxy>(&r).await?;

        let available = proxy.get_actions().await.map_err(|e| e.to_string())?;
        let wanted = action.trim().to_lowercase();
        let index = available
            .iter()
            .position(|(name, _, _)| name.to_lowercase() == wanted)
            .ok_or_else(|| {
                let names: Vec<&str> = available.iter().map(|(n, _, _)| n.as_str()).collect();
                if names.is_empty() {
                    format!("`{element}` has nothing it can be asked to do")
                } else {
                    format!("`{element}` cannot `{action}`; it offers: {}", names.join(", "))
                }
            })?;

        match proxy.do_action(index as i32).await {
            Ok(true) => Ok(available[index].0.clone()),
            Ok(false) => Err(format!("the application refused `{action}`")),
            Err(e) => Err(e.to_string()),
        }
    }
}

/// One line describing a window, from what is in it.
///
/// Counted by role rather than listed, because "a dialog with two text fields and two buttons" is
/// what someone would say, and naming all four is what a transcript would do.
fn summarise(elements: &[Element]) -> String {
    if elements.is_empty() {
        return "an empty window".to_string();
    }
    let mut counts: HashMap<&str, usize> = HashMap::new();
    for e in elements {
        *counts.entry(e.role.as_str()).or_default() += 1;
    }
    // The first named element is almost always the window's own title or heading.
    let lead = elements
        .iter()
        .find(|e| !e.name.is_empty())
        .map(|e| e.name.clone())
        .unwrap_or_else(|| "untitled".to_string());

    let mut parts: Vec<String> = counts
        .into_iter()
        .filter(|(role, _)| *role != "filler" && *role != "panel")
        .map(|(role, n)| if n == 1 { format!("1 {role}") } else { format!("{n} {role}s") })
        .collect();
    parts.sort();
    parts.truncate(5);

    if parts.is_empty() {
        lead
    } else {
        format!("{lead} — {}", parts.join(", "))
    }
}

#[cfg(test)]
#[path = "atspi_tests.rs"]
mod tests;
