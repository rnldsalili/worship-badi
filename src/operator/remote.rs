//! The operator's side of the local-network server ([remote](crate::remote)): starts and stops it as Settings asks,
//! keeps `remote::Status` for Settings and the connect dialog, and sends connected screens the stage display's
//! state, only when it changes and only while a screen is connected.
use super::*;
use crate::remote::{self, Server, Status};
use futures::StreamExt as _;

actions!(operator, [ConnectDevices]);

/// The server as the operator runs it.
#[derive(Default)]
pub(super) struct RemoteServer {
    /// The settings it was started with: `Some(port typed)` while on. A failed start is kept too, so an unrelated
    /// change of the prefs doesn't try again.
    choice: Option<Option<u16>>,
    feed: Option<Entity<RemoteFeed>>,
}

impl Operator {
    /// Starts, restarts or stops the server to match the `remote` and `remote_port` settings, at once.
    pub(super) fn sync_remote(&mut self, cx: &mut Context<Self>) {
        let prefs = self.prefs.read(cx);
        let choice = prefs.remote.then_some(prefs.remote_port);
        if choice == self.remote.choice {
            return;
        }
        // Stopped now, not when GPUI releases the entity: a restart takes its port again.
        if let Some(feed) = self.remote.feed.take() {
            feed.update(cx, |feed, _| feed.server = None);
        }
        self.remote.choice = choice;
        let status = match choice {
            None => Status::default(),
            Some(port) => {
                let qa = crate::qa::on();
                let (tell, counts) = futures::channel::mpsc::unbounded();
                let started = remote::bind(&remote::ports(port, qa), qa)
                    .and_then(|listener| Server::start(listener, tell).map_err(|e| e.to_string()));
                match started {
                    Ok(server) => {
                        let port = server.port();
                        let (operator, live) = (cx.entity(), self.live.clone());
                        self.remote.feed = Some(cx.new(|cx| RemoteFeed::new(&operator, &live, server, counts, cx)));
                        Status { port: Some(port), ..Status::default() }
                    }
                    Err(error) => Status { error: Some(error), ..Status::default() },
                }
            }
        };
        cx.set_global(status);
        cx.notify();
    }
}

/// Sends the stage to connected screens: `stage_wire` after every change of the operator or `Live`, and once a
/// second for what changes by itself (the clock's minute, a media file's position). Sends only what changed.
pub(super) struct RemoteFeed {
    operator: WeakEntity<Operator>,
    /// None once stopped.
    server: Option<Server>,
    /// The stage as last sent, its `now` left 0.
    sent: Option<remote::wire::Stage>,
    /// The once-a-second look, while a screen is connected.
    tick: Option<Task<()>>,
    _subscriptions: [Subscription; 2],
    _counts: Task<()>,
}

impl RemoteFeed {
    fn new(
        operator: &Entity<Operator>,
        live: &Entity<Live>,
        server: Server,
        mut counts: futures::channel::mpsc::UnboundedReceiver<usize>,
        cx: &mut Context<Self>,
    ) -> Self {
        let subscriptions =
            [cx.observe(operator, |this, _, cx| this.refresh(cx)), cx.observe(live, |this, _, cx| this.refresh(cx))];
        let counts = cx.spawn(async move |this, cx| {
            while let Some(screens) = counts.next().await {
                if this.update(cx, |this, cx| this.screens(screens, cx)).is_err() {
                    break;
                }
            }
        });
        let operator = operator.downgrade();
        Self { operator, server: Some(server), sent: None, tick: None, _subscriptions: subscriptions, _counts: counts }
    }

    fn screens(&mut self, screens: usize, cx: &mut Context<Self>) {
        // A count still on its way from a server just stopped must not land on the next one's status.
        if self.server.is_none() {
            return;
        }
        cx.update_global::<Status, _>(|status, _| status.screens = screens);
        if screens == 0 {
            // The server forgot what it sent; the next screen gets it all again.
            (self.tick, self.sent) = (None, None);
            return;
        }
        if self.tick.is_none() {
            self.tick = Some(cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor().timer(super::stage::until_next_second()).await;
                    if this.update(cx, |this, cx| this.refresh(cx)).is_err() {
                        break;
                    }
                }
            }));
        }
        self.refresh(cx);
    }

    /// Sends the stage if a screen is connected and it changed. Nothing is gathered while none is.
    fn refresh(&mut self, cx: &mut Context<Self>) {
        let Some(server) = self.server.as_ref().filter(|s| s.screens() > 0) else { return };
        let Some(operator) = self.operator.upgrade() else { return };
        let mut stage = operator.read(cx).stage_wire(cx);
        if let Some(sent) = &self.sent {
            remote::wire::steady(sent, &mut stage);
            if *sent == stage {
                return;
            }
        }
        self.sent = Some(stage.clone());
        stage.now = remote::ms(std::time::Instant::now());
        match serde_json::to_string(&stage) {
            Ok(json) => server.publish("stage", json),
            Err(e) => log::error!("can't send the stage: {e}"),
        }
    }
}

impl Operator {
    /// The QA channel's `remote_url` and `remote_screens` ([qa](crate::qa)): the server as this computer reaches it.
    pub(super) fn qa_remote(state: &mut crate::qa::State, cx: &App) {
        let status = cx.try_global::<Status>().cloned().unwrap_or_default();
        state.remote_url = status.port.map(|port| format!("http://127.0.0.1:{port}"));
        state.remote_screens = status.screens;
    }
}

#[cfg(test)]
mod tests {
    use crate::remote::server_tests::{next_event, serve, stream};

    /// The feed's half that needs no window: what it publishes reaches a screen as one `stage` event.
    #[test]
    fn a_published_stage_reaches_a_screen() {
        let (server, _counts) = serve();
        let mut screen = stream(server.port());
        let stage = crate::remote::wire::Stage { layout: "lyrics", clock: "9:41".into(), ..Default::default() };
        server.publish("stage", serde_json::to_string(&stage).unwrap());
        let (name, data) = next_event(&mut screen);
        assert_eq!(name, "stage");
        let back: serde_json::Value = serde_json::from_str(&data).unwrap();
        assert_eq!((back["layout"].as_str(), back["clock"].as_str()), (Some("lyrics"), Some("9:41")));
    }
}
