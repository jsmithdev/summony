use std::sync::Arc;

use gtk4::prelude::*;
use tracing::info;

use crate::config::ConfigStore;
use crate::engine::EngineHandle;
use crate::ipc::protocol::Response;
use crate::search::ResultsState;
use crate::ui::layout::build;
use crate::ui::widgets::{Sidebar, WidgetHost, resolve_widgets};

use super::view::View;
use super::{SearchController, UiController};

impl UiController {
    pub fn new(
        app: &gtk4::Application,
        engine: Arc<EngineHandle>,
        runtime: tokio::runtime::Handle,
        config: Arc<ConfigStore>,
    ) -> Self {
        let show_started = Arc::new(std::sync::Mutex::new(None));
        let cfg = config.get();
        let has_widgets = !resolve_widgets(&cfg.enabled_widgets).is_empty();
        let mut widgets = WidgetHost::new();
        let mut main_widgets = WidgetHost::new();
        let mut sidebar = Sidebar::new();
        let layout = build(
            app,
            &show_started,
            &cfg,
            runtime.clone(),
            &mut widgets,
            &mut main_widgets,
            &mut sidebar,
        );
        Self {
            app: app.clone(),
            layout: Some(layout),
            show_started,
            search: SearchController {
                engine,
                runtime,
                state: ResultsState::new(),
                generation: 0,
                debounce: None,
                last_query: None,
            },
            config,
            sidebar,
            widgets,
            main_widgets,
            sidebar_side: cfg.sidebar,
            enabled_widgets: cfg.enabled_widgets,
            has_widgets,
            sidebar_open: false,
            clock_12h: cfg.clock_12h,
            workspaces: Vec::new(),
            view: View::Apps,
            close_id: 0,
        }
    }

    pub fn close(&mut self) -> Response {
        if let Some(layout) = self.layout.take() {
            layout.clock_source.remove();
            layout.bt.stop();
            layout.media.stop();
            layout.wifi.stop();
            layout.audio.stop();
            layout.notif.stop();
            layout.window.destroy();
            // The scrim is a separate window — destroy it too, or a close
            // while it is up would leave the darkening on the desktop.
            layout.scrim.destroy();
            info!("window closed (daemon keeps running)");
        }
        self.sidebar.stop();
        self.widgets.clear();
        self.main_widgets.clear();
        self.cancel_debounce();
        self.search.state.clear();
        self.search.last_query = None;
        self.view = View::Apps;
        Response::ok()
    }
}
