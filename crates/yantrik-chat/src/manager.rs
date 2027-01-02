//! ProviderManager — spawns and monitors provider threads.
//!
//! One OS thread per active provider. Each thread runs the provider's
//! poll() or WebSocket loop and pushes InboundEvents to the router.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use crossbeam_channel::Sender;

use crate::model::*;
use crate::provider::*;
use crate::router::RouterEvent;

/// Status of a managed provider thread.
#[derive(Debug)]
pub struct ProviderStatus {
    pub id: String,
    pub health: ProviderHealth,
    pub last_event_at: Option<Instant>,
    pub error_count: u32,
    pub events_received: u64,
}

/// Manages provider lifecycle: connect, run, reconnect, health.
pub struct ProviderManager {
    /// Running provider threads, each with the word that ends it.
    threads: HashMap<String, (JoinHandle<()>, Arc<AtomicBool>)>,
    /// Shared status map.
    statuses: Arc<Mutex<HashMap<String, ProviderStatus>>>,
    /// Channel to push events to the router.
    event_tx: Sender<(String, InboundEvent)>,
    /// Optional channel for router events (health changes).
    router_event_tx: Option<Sender<RouterEvent>>,
    /// Where each started provider is recorded for the router to reach (`router::Channels`).
    channels: Option<crate::router::Channels>,
}

impl ProviderManager {
    pub fn new(
        event_tx: Sender<(String, InboundEvent)>,
        router_event_tx: Option<Sender<RouterEvent>>,
    ) -> Self {
        Self {
            threads: HashMap::new(),
            statuses: Arc::new(Mutex::new(HashMap::new())),
            event_tx,
            router_event_tx,
            channels: None,
        }
    }

    /// Record each provider this starts where the router reaches it: without this, nothing it
    /// says can be answered.
    pub fn with_channels(mut self, channels: crate::router::Channels) -> Self {
        self.channels = Some(channels);
        self
    }

    /// Start a provider in its own thread.
    /// Takes ownership of the provider. One that runs under the same id is stopped first.
    pub fn start_provider(&mut self, mut provider: Box<dyn ChatProvider>) {
        let id = provider.id().to_string();
        self.stop_provider(&id);
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = Arc::clone(&stop);
        let tx = self.event_tx.clone();
        let statuses = Arc::clone(&self.statuses);
        let router_tx = self.router_event_tx.clone();
        let provider_id = id.clone();

        // Initialize status
        if let Ok(mut map) = statuses.lock() {
            map.insert(id.clone(), ProviderStatus {
                id: id.clone(),
                health: ProviderHealth::Connecting,
                last_event_at: None,
                error_count: 0,
                events_received: 0,
            });
        }

        // Before the provider moves to its thread: how to send to it, and what it can carry.
        if let Some(channels) = &self.channels {
            let outbound = provider.outbound();
            if outbound.is_none() {
                tracing::warn!(provider = %id, "this channel cannot send yet: messages on it are read and not answered");
            }
            if let Ok(mut map) = channels.lock() {
                map.insert(id.clone(), crate::router::Channel { capabilities: provider.capabilities(), outbound });
            }
        }

        let handle = thread::Builder::new()
            .name(format!("chat-{}", id))
            .spawn(move || {
                provider_loop(&provider_id, &mut *provider, &tx, &statuses, &router_tx, &stopped);
            })
            .expect("Failed to spawn provider thread");

        tracing::info!(provider = %id, "Chat provider thread started");
        self.threads.insert(id, (handle, stop));
    }

    /// Stop one provider, at once as far as anybody can tell: nothing more is sent through it, and
    /// what its last question to the server still brings is dropped. Its thread ends with that question.
    pub fn stop_provider(&mut self, id: &str) {
        let Some((_, stop)) = self.threads.remove(id) else { return };
        stop.store(true, Ordering::SeqCst);
        if let Some(channels) = &self.channels {
            channels.lock().unwrap_or_else(|e| e.into_inner()).remove(id);
        }
        self.statuses.lock().unwrap_or_else(|e| e.into_inner()).remove(id);
        tracing::info!(provider = %id, "Chat provider stopped");
    }

    /// Get current status of all providers.
    pub fn statuses(&self) -> Vec<ProviderStatus> {
        if let Ok(map) = self.statuses.lock() {
            map.values().map(|s| ProviderStatus {
                id: s.id.clone(),
                health: s.health,
                last_event_at: s.last_event_at,
                error_count: s.error_count,
                events_received: s.events_received,
            }).collect()
        } else {
            vec![]
        }
    }

    /// Check if a provider thread is still running.
    pub fn is_running(&self, id: &str) -> bool {
        self.threads.get(id).map(|(h, _)| !h.is_finished()).unwrap_or(false)
    }

    /// Stop all providers.
    pub fn stop_all(&mut self) {
        for id in self.threads.keys().cloned().collect::<Vec<_>>() {
            self.stop_provider(&id);
        }
        tracing::info!("All chat provider threads stopped");
    }
}

/// Main loop for a single provider thread.
fn provider_loop(
    id: &str,
    provider: &mut dyn ChatProvider,
    tx: &Sender<(String, InboundEvent)>,
    statuses: &Arc<Mutex<HashMap<String, ProviderStatus>>>,
    router_tx: &Option<Sender<RouterEvent>>,
    stop: &AtomicBool,
) {
    let stopped = || stop.load(Ordering::SeqCst);
    let mut backoff = Duration::from_secs(1);
    let max_backoff = Duration::from_secs(60);
    let mut consecutive_errors: u32 = 0;

    while !stopped() {
        // Connect
        update_health(id, ProviderHealth::Connecting, statuses, router_tx);
        match provider.connect() {
            Ok(()) => {
                tracing::info!(provider = id, "Connected");
                update_health(id, ProviderHealth::Connected, statuses, router_tx);
                backoff = Duration::from_secs(1);
                consecutive_errors = 0;
            }
            Err(_) => {
                tracing::error!(provider = id, "Connection failed, retrying");
                update_health(id, ProviderHealth::Error, statuses, router_tx);
                increment_errors(id, statuses);
                wait(backoff, &stopped);
                backoff = (backoff * 2).min(max_backoff);
                continue;
            }
        }

        // Poll loop
        while !stopped() {
            let polled = provider.poll();
            if stopped() {
                break;
            }
            match polled {
                Ok(events) => {
                    consecutive_errors = 0;
                    for event in events {
                        if tx.send((id.to_string(), event)).is_err() {
                            // Router channel closed — exit thread
                            tracing::info!(provider = id, "Router channel closed, exiting");
                            let _ = provider.disconnect();
                            return;
                        }
                        increment_events(id, statuses);
                    }
                }
                Err(ChatError::RateLimited(secs)) => {
                    tracing::warn!(provider = id, wait_secs = secs, "Rate limited");
                    wait(Duration::from_secs(secs), &stopped);
                }
                Err(ChatError::Network(_)) => {
                    tracing::warn!(provider = id, "Network error, reconnecting");
                    consecutive_errors += 1;
                    increment_errors(id, statuses);
                    if consecutive_errors > 10 {
                        update_health(id, ProviderHealth::Error, statuses, router_tx);
                    }
                    break; // Break inner loop → reconnect
                }
                Err(_) => {
                    tracing::error!(provider = id, "Poll error");
                    consecutive_errors += 1;
                    increment_errors(id, statuses);
                    if consecutive_errors > 5 {
                        break; // Reconnect after too many errors
                    }
                    thread::sleep(Duration::from_secs(2));
                }
            }
        }

        // Disconnect before reconnecting
        let _ = provider.disconnect();
        if stopped() {
            return;
        }
        update_health(id, ProviderHealth::Disconnected, statuses, router_tx);

        // Backoff before reconnect
        wait(backoff, &stopped);
        backoff = (backoff * 2).min(max_backoff);
    }
}

/// Sleep for `how_long`, or until the provider is stopped.
fn wait(how_long: Duration, stopped: &impl Fn() -> bool) {
    let until = Instant::now() + how_long;
    while !stopped() && Instant::now() < until {
        thread::sleep(Duration::from_millis(200).min(how_long));
    }
}

fn update_health(
    id: &str,
    health: ProviderHealth,
    statuses: &Arc<Mutex<HashMap<String, ProviderStatus>>>,
    router_tx: &Option<Sender<RouterEvent>>,
) {
    if let Ok(mut map) = statuses.lock() {
        if let Some(status) = map.get_mut(id) {
            status.health = health;
        }
    }
    if let Some(tx) = router_tx {
        let _ = tx.send(RouterEvent::ProviderStatus {
            provider: id.to_string(),
            health,
        });
    }
}

fn increment_errors(id: &str, statuses: &Arc<Mutex<HashMap<String, ProviderStatus>>>) {
    if let Ok(mut map) = statuses.lock() {
        if let Some(status) = map.get_mut(id) {
            status.error_count += 1;
        }
    }
}

fn increment_events(id: &str, statuses: &Arc<Mutex<HashMap<String, ProviderStatus>>>) {
    if let Ok(mut map) = statuses.lock() {
        if let Some(status) = map.get_mut(id) {
            status.events_received += 1;
            status.last_event_at = Some(Instant::now());
        }
    }
}

#[cfg(test)]
mod stop_tests {
    use super::*;
    use crossbeam_channel::{unbounded, Receiver};

    /// Each question waits for the test, and then brings one message.
    struct Slow {
        asked: Sender<()>,
        answer: Receiver<()>,
    }

    impl ChatProvider for Slow {
        fn id(&self) -> &'static str {
            "fake"
        }
        fn capabilities(&self) -> ProviderCapabilities {
            ProviderCapabilities::minimal()
        }
        fn connect(&mut self) -> Result<(), ChatError> {
            Ok(())
        }
        fn disconnect(&mut self) -> Result<(), ChatError> {
            Ok(())
        }
        fn health(&self) -> ProviderHealth {
            ProviderHealth::Connected
        }
        fn poll(&mut self) -> Result<Vec<InboundEvent>, ChatError> {
            let _ = self.asked.send(());
            self.answer.recv().map_err(|_| ChatError::Internal("the test is over".into()))?;
            let conversation = ConversationRef::direct("fake", "person");
            let actor = ActorRef { id: "person".into(), display_name: String::new(), is_bot: false };
            Ok(vec![InboundEvent::Typing(TypingEvent { conversation, actor })])
        }
        fn send(&mut self, _: &ConversationRef, _: &OutboundMessage) -> Result<SendReceipt, ChatError> {
            Err(ChatError::Unsupported)
        }
    }

    fn slow() -> (Box<Slow>, Receiver<()>, Sender<()>) {
        let (asked, was_asked) = unbounded();
        let (go, answer) = unbounded();
        (Box::new(Slow { asked, answer }), was_asked, go)
    }

    #[test]
    fn what_a_stopped_poller_still_brings_goes_nowhere_and_the_new_one_is_heard() {
        let (tx, heard) = unbounded();
        let mut manager = ProviderManager::new(tx, None);
        let (old, old_asked, old_go) = slow();
        manager.start_provider(old);
        old_asked.recv().unwrap();
        // The same channel under another key: the old one is in the middle of its question.
        let (new, new_asked, new_go) = slow();
        manager.start_provider(new);
        new_asked.recv().unwrap();
        old_go.send(()).unwrap();
        assert!(old_asked.recv_timeout(Duration::from_secs(5)).is_err(), "it asks nothing more");
        assert!(heard.try_recv().is_err(), "and what it brought is dropped");
        new_go.send(()).unwrap();
        assert!(heard.recv_timeout(Duration::from_secs(5)).is_ok());
        manager.stop_provider("fake");
        assert!(!manager.is_running("fake"));
    }
}
