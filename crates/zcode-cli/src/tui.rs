//! Interactive terminal UI (ratatui + crossterm) over the shared agent core.
//! All key/event handling logic lives in the pure `TuiState` reducer so it
//! is unit-testable without a real terminal; `run_tui` is the thin shell.

use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyModifiers};
use crossterm::terminal::{
    disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen,
};
use crossterm::ExecutableCommand;
use ratatui::backend::CrosstermBackend;
use ratatui::layout::{Constraint, Direction, Layout};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph, Wrap};
use ratatui::Terminal;
use std::io::{IsTerminal, Stdout};
use std::sync::Arc;
use tokio::sync::mpsc;
use zcode_agent::AgentRuntime;
use zcode_core::{AgentEvent, Session};
use zcode_tools::CancelToken;

#[derive(Debug, PartialEq)]
pub enum TuiAction {
    None,
    Send(String),
    Quit,
    NewSession,
    NextSession,
    Clear,
}

#[derive(Clone)]
pub struct TuiState {
    pub messages: Vec<(String, String)>, // (role, content)
    pub input: String,
    pub status: String,
    pub model: String,
    pub permission_mode: String,
    pub busy: bool,
}
impl TuiState {
    pub fn new(model: String, permission_mode: String) -> Self {
        Self {
            messages: vec![("system".into(), "Zcode-Rust TUI — type a message, Enter to send. Ctrl+N new session, Ctrl+S next session, Ctrl+L clear, Ctrl+C quit.".into())],
            input: String::new(),
            status: "ready".into(),
            model,
            permission_mode,
            busy: false,
        }
    }
    pub fn handle_key(&mut self, key: KeyEvent) -> TuiAction {
        if key.modifiers.contains(KeyModifiers::CONTROL) {
            return match key.code {
                KeyCode::Char('c') => TuiAction::Quit,
                KeyCode::Char('n') => TuiAction::NewSession,
                KeyCode::Char('s') => TuiAction::NextSession,
                KeyCode::Char('l') => TuiAction::Clear,
                _ => TuiAction::None,
            };
        }
        match key.code {
            KeyCode::Enter => {
                let text = self.input.trim().to_string();
                if text.is_empty() || self.busy {
                    TuiAction::None
                } else {
                    self.input.clear();
                    self.busy = true;
                    self.messages.push(("user".into(), text.clone()));
                    TuiAction::Send(text)
                }
            }
            KeyCode::Backspace => {
                self.input.pop();
                TuiAction::None
            }
            KeyCode::Char(c) => {
                self.input.push(c);
                TuiAction::None
            }
            _ => TuiAction::None,
        }
    }
    pub fn on_event(&mut self, ev: &AgentEvent) {
        match ev {
            AgentEvent::TextDelta { text } => {
                if text.is_empty() {
                    return;
                }
                if let Some(last) = self.messages.last_mut() {
                    if last.0 == "assistant" {
                        last.1.push_str(text);
                        return;
                    }
                }
                self.messages.push(("assistant".into(), text.clone()));
            }
            AgentEvent::ToolCallStart { name, .. } => {
                self.messages.push(("tool".into(), format!("▶ {name} …")))
            }
            AgentEvent::ToolResult { name, success, .. } => self.messages.push((
                "tool".into(),
                format!("{} {name}", if *success { "✓" } else { "✗" }),
            )),
            AgentEvent::ApprovalRequested { tool, risk, .. } => {
                self.status = format!(
                    "approval requested: {tool} ({risk}) — CLI auto-denies; use web/desktop UI"
                );
                self.messages.push((
                    "approval".into(),
                    format!("approval: {tool} ({risk}) auto-denied in CLI"),
                ));
            }
            AgentEvent::Usage { usage } => {
                self.status = format!("usage {} tokens · ready", usage.total_tokens)
            }
            AgentEvent::ContextCompacted { omitted } => self.messages.push((
                "system".into(),
                format!("[context compacted: {omitted} messages omitted]"),
            )),
            AgentEvent::Done { .. } => {
                self.busy = false;
                self.status = "ready".into();
            }
            AgentEvent::Error { message } => {
                self.busy = false;
                self.status = format!("error: {message}");
                self.messages.push(("error".into(), message.clone()));
            }
        }
    }
    pub fn render_lines(&self) -> Vec<Line<'static>> {
        self.messages
            .iter()
            .map(|(role, content)| {
                let style_role = match role.as_str() {
                    "user" => Span::raw("▸ "),
                    "assistant" => Span::raw(""),
                    "tool" => Span::raw("  "),
                    _ => Span::raw("· "),
                };
                Line::from(vec![style_role, Span::raw(format!("{content}"))])
            })
            .collect()
    }
}

pub async fn run_tui<F, Fut>(
    rt: Arc<AgentRuntime>,
    initial: Session,
    fallback: F,
) -> anyhow::Result<()>
where
    F: FnOnce(Arc<AgentRuntime>, Session) -> Fut,
    Fut: std::future::Future<Output = anyhow::Result<()>>,
{
    if !std::io::stdout().is_terminal() {
        eprintln!("zcode-rust tui: stdout is not a terminal; falling back to REPL");
        return fallback(rt, initial).await;
    }
    let mut state = TuiState::new(
        rt.config.model.clone(),
        format!("{:?}", rt.config.permission_mode),
    );
    let session = Arc::new(std::sync::Mutex::new(initial));
    let (ev_tx, mut ev_rx) = mpsc::channel::<AgentEvent>(256);
    enable_raw_mode()?;
    let mut stdout: Stdout = std::io::stdout();
    stdout.execute(EnterAlternateScreen)?;
    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend)?;
    let result = tui_loop(&mut terminal, &rt, &session, &mut state, &ev_tx, &mut ev_rx).await;
    // Always restore the terminal, even on error.
    let _ = disable_raw_mode();
    let _ = terminal.show_cursor();
    let _ = terminal.backend_mut().execute(LeaveAlternateScreen);
    result
}

async fn tui_loop(
    terminal: &mut Terminal<CrosstermBackend<Stdout>>,
    rt: &Arc<AgentRuntime>,
    session: &Arc<std::sync::Mutex<Session>>,
    state: &mut TuiState,
    ev_tx: &mpsc::Sender<AgentEvent>,
    ev_rx: &mut mpsc::Receiver<AgentEvent>,
) -> anyhow::Result<()> {
    let mut session_ids: Vec<String> = Vec::new();
    if let Some(store) = &rt.store {
        if let Ok(list) = store.list_sessions(50) {
            session_ids = list.iter().map(|s| s.id.clone()).collect();
        }
    }
    let mut session_idx = 0usize;
    loop {
        terminal.draw(|frame| {
            let chunks = Layout::default()
                .direction(Direction::Vertical)
                .constraints([
                    Constraint::Min(3),
                    Constraint::Length(3),
                    Constraint::Length(1),
                ])
                .split(frame.area());
            let lines = state.render_lines();
            let total = lines.len() as u16;
            let height = chunks[0].height.saturating_sub(2);
            let start = total.saturating_sub(height);
            let view: Vec<Line<'static>> = lines.into_iter().skip(start as usize).collect();
            frame.render_widget(
                Paragraph::new(view)
                    .block(Block::default().borders(Borders::ALL).title(" Zcode-Rust "))
                    .wrap(Wrap { trim: false }),
                chunks[0],
            );
            frame.render_widget(
                Paragraph::new(state.input.clone()).block(
                    Block::default()
                        .borders(Borders::ALL)
                        .title(" message (Enter to send) "),
                ),
                chunks[1],
            );
            frame.render_widget(
                Paragraph::new(format!(
                    "{} · {} · {} · Ctrl+N new · Ctrl+S next session · Ctrl+C quit",
                    state.model, state.permission_mode, state.status
                )),
                chunks[2],
            );
            frame.set_cursor_position((
                chunks[1].x + 1 + state.input.chars().count() as u16,
                chunks[1].y + 1,
            ));
        })?;
        while let Ok(ev) = ev_rx.try_recv() {
            state.on_event(&ev);
        }
        if event::poll(std::time::Duration::from_millis(50))? {
            if let Event::Key(key) = event::read()? {
                if key.kind == event::KeyEventKind::Release {
                    continue;
                }
                match state.handle_key(key) {
                    TuiAction::Quit => break,
                    TuiAction::Clear => state.messages.clear(),
                    TuiAction::NewSession => {
                        let s = session.lock().unwrap();
                        let mut fresh = Session::new(s.workspace.clone(), s.model.clone());
                        fresh.id = zcode_core::new_id();
                        *session.lock().unwrap() = fresh;
                        state.messages.push(("system".into(), "new session".into()));
                        state.status = "new session".into();
                    }
                    TuiAction::NextSession => {
                        if !session_ids.is_empty() && session_ids.len() > 1 {
                            session_idx = (session_idx + 1) % session_ids.len();
                            if let Some(store) = &rt.store {
                                if let Ok(Some(loaded)) =
                                    store.load_session(&session_ids[session_idx])
                                {
                                    *session.lock().unwrap() = loaded;
                                    state.messages.clear();
                                    state.messages.push((
                                        "system".into(),
                                        format!(
                                            "loaded session {}",
                                            &session_ids[session_idx]
                                                [..8.min(session_ids[session_idx].len())]
                                        ),
                                    ));
                                }
                            }
                        }
                    }
                    TuiAction::Send(text) => {
                        let rt2 = rt.clone();
                        let sess2 = session.clone();
                        let tx2 = ev_tx.clone();
                        tokio::spawn(async move {
                            // Take ownership of the session for the run (the
                            // lock is never held across an await).
                            let mut owned = {
                                let mut guard = sess2.lock().unwrap();
                                let placeholder =
                                    Session::new(guard.workspace.clone(), guard.model.clone());
                                std::mem::replace(&mut *guard, placeholder)
                            };
                            let _ = rt2
                                .run_turn(&mut owned, &text, CancelToken::new(), tx2)
                                .await;
                            *sess2.lock().unwrap() = owned;
                        });
                    }
                    TuiAction::None => {}
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }
    fn ctrl(c: char) -> KeyEvent {
        KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL)
    }
    #[test]
    fn typing_and_send() {
        let mut s = TuiState::new("m".into(), "Ask".into());
        for c in "hello".chars() {
            assert_eq!(s.handle_key(key(KeyCode::Char(c))), TuiAction::None);
        }
        assert_eq!(s.input, "hello");
        assert_eq!(
            s.handle_key(key(KeyCode::Enter)),
            TuiAction::Send("hello".into())
        );
        assert!(s.input.is_empty() && s.busy);
        // busy blocks resend
        assert_eq!(s.handle_key(key(KeyCode::Enter)), TuiAction::None);
    }
    #[test]
    fn backspace_and_controls() {
        let mut s = TuiState::new("m".into(), "Ask".into());
        s.handle_key(key(KeyCode::Char('a')));
        s.handle_key(key(KeyCode::Backspace));
        assert!(s.input.is_empty());
        assert_eq!(s.handle_key(ctrl('c')), TuiAction::Quit);
        assert_eq!(s.handle_key(ctrl('n')), TuiAction::NewSession);
        assert_eq!(s.handle_key(ctrl('s')), TuiAction::NextSession);
        assert_eq!(s.handle_key(ctrl('l')), TuiAction::Clear);
    }
    #[test]
    fn events_append_and_close_busy() {
        let mut s = TuiState::new("m".into(), "Ask".into());
        s.busy = true;
        s.on_event(&AgentEvent::TextDelta { text: "hi ".into() });
        s.on_event(&AgentEvent::TextDelta {
            text: "there".into(),
        });
        assert!(s.messages.iter().any(|(_, c)| c.contains("hi there")));
        s.on_event(&AgentEvent::ToolCallStart {
            id: "1".into(),
            name: "read_file".into(),
            arguments: serde_json::json!({}),
        });
        s.on_event(&AgentEvent::ToolResult {
            id: "1".into(),
            name: "read_file".into(),
            output: "x".into(),
            success: true,
        });
        s.on_event(&AgentEvent::Done { turns: 2 });
        assert!(!s.busy);
        s.on_event(&AgentEvent::ApprovalRequested {
            id: "a".into(),
            tool: "bash".into(),
            arguments: serde_json::json!({}),
            risk: "high".into(),
            reason: "shell".into(),
            expires_at: 0,
        });
        assert!(s.status.contains("approval"));
    }
}
