//! Dashboard state and key handling, independent of the terminal.

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError};

use nereus_cleaner::Scan;
use nereus_monitor::{ProcessOrder, Snapshot};
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

/// Dashboard tabs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tab {
    Overview,
    Processes,
    Disks,
    Cleanup,
}

impl Tab {
    pub(crate) const ALL: [Tab; 4] = [Tab::Overview, Tab::Processes, Tab::Disks, Tab::Cleanup];

    pub(crate) fn title(self) -> &'static str {
        match self {
            Tab::Overview => "Overview",
            Tab::Processes => "Processes",
            Tab::Disks => "Disks",
            Tab::Cleanup => "Cleanup preview",
        }
    }

    fn index(self) -> usize {
        Tab::ALL.iter().position(|t| *t == self).unwrap_or(0)
    }

    fn offset(self, by: isize) -> Tab {
        let len = Tab::ALL.len().cast_signed();
        let index = (self.index().cast_signed() + by).rem_euclid(len);
        Tab::ALL[index.cast_unsigned()]
    }
}

/// State of the cleanup preview.
pub(crate) enum Cleanup {
    Scanning(Receiver<Scan>),
    Ready(Scan),
    Failed,
}

/// Everything the view needs to draw a frame.
pub(crate) struct App {
    pub(crate) tab: Tab,
    pub(crate) snapshot: Option<Snapshot>,
    pub(crate) order: ProcessOrder,
    pub(crate) cleanup: Cleanup,
    pub(crate) scroll: usize,
    pub(crate) home: PathBuf,
    pub(crate) quit: bool,
}

impl App {
    pub(crate) fn new(tab: Tab, home: PathBuf) -> Self {
        Self {
            tab,
            snapshot: None,
            order: ProcessOrder::Cpu,
            cleanup: Cleanup::Failed,
            scroll: 0,
            home,
            quit: false,
        }
    }

    /// Picks up a finished background scan.
    pub(crate) fn poll_cleanup(&mut self) {
        if let Cleanup::Scanning(rx) = &self.cleanup {
            match rx.try_recv() {
                Ok(scan) => self.cleanup = Cleanup::Ready(scan),
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => self.cleanup = Cleanup::Failed,
            }
        }
    }

    /// Handles a key press. Returns `true` when a new cleanup scan is requested.
    pub(crate) fn handle_key(&mut self, key: KeyEvent) -> bool {
        let ctrl_c =
            key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c');
        match key.code {
            _ if ctrl_c => self.quit = true,
            KeyCode::Char('q') | KeyCode::Esc => self.quit = true,
            KeyCode::Tab | KeyCode::Right | KeyCode::Char('l') => self.switch(self.tab.offset(1)),
            KeyCode::BackTab | KeyCode::Left | KeyCode::Char('h') => {
                self.switch(self.tab.offset(-1))
            }
            KeyCode::Char(c @ '1'..='4') => {
                let index = usize::from(c as u8 - b'1');
                self.switch(Tab::ALL[index]);
            }
            KeyCode::Down | KeyCode::Char('j') => self.scroll = self.scroll.saturating_add(1),
            KeyCode::Up | KeyCode::Char('k') => self.scroll = self.scroll.saturating_sub(1),
            KeyCode::PageDown => self.scroll = self.scroll.saturating_add(10),
            KeyCode::PageUp => self.scroll = self.scroll.saturating_sub(10),
            KeyCode::Home => self.scroll = 0,
            KeyCode::Char('s') if self.tab == Tab::Processes => {
                self.order = match self.order {
                    ProcessOrder::Cpu => ProcessOrder::Memory,
                    ProcessOrder::Memory => ProcessOrder::Cpu,
                };
            }
            KeyCode::Char('r') if self.tab == Tab::Cleanup => return true,
            _ => {}
        }
        false
    }

    fn switch(&mut self, tab: Tab) {
        self.tab = tab;
        self.scroll = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    #[test]
    fn navigates_tabs_with_wraparound() {
        let mut app = App::new(Tab::Overview, PathBuf::from("/Users/me"));
        app.handle_key(key(KeyCode::Left));
        assert_eq!(app.tab, Tab::Cleanup);
        app.handle_key(key(KeyCode::Tab));
        assert_eq!(app.tab, Tab::Overview);
        app.handle_key(key(KeyCode::Char('3')));
        assert_eq!(app.tab, Tab::Disks);
    }

    #[test]
    fn quits_on_q_escape_and_ctrl_c() {
        for event in [
            key(KeyCode::Char('q')),
            key(KeyCode::Esc),
            KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL),
        ] {
            let mut app = App::new(Tab::Overview, PathBuf::new());
            app.handle_key(event);
            assert!(app.quit);
        }
    }

    #[test]
    fn sort_toggle_only_on_processes_tab() {
        let mut app = App::new(Tab::Overview, PathBuf::new());
        app.handle_key(key(KeyCode::Char('s')));
        assert_eq!(app.order, ProcessOrder::Cpu);
        app.tab = Tab::Processes;
        app.handle_key(key(KeyCode::Char('s')));
        assert_eq!(app.order, ProcessOrder::Memory);
    }

    #[test]
    fn rescan_only_on_cleanup_tab() {
        let mut app = App::new(Tab::Overview, PathBuf::new());
        assert!(!app.handle_key(key(KeyCode::Char('r'))));
        app.tab = Tab::Cleanup;
        assert!(app.handle_key(key(KeyCode::Char('r'))));
    }

    #[test]
    fn scrolling_saturates_and_resets_on_tab_change() {
        let mut app = App::new(Tab::Processes, PathBuf::new());
        app.handle_key(key(KeyCode::Up));
        assert_eq!(app.scroll, 0);
        app.handle_key(key(KeyCode::PageDown));
        assert_eq!(app.scroll, 10);
        app.handle_key(key(KeyCode::Tab));
        assert_eq!(app.scroll, 0);
    }
}
