// SPDX-License-Identifier: AGPL-3.0-or-later
//! The terminal interface of uflosc: everything with the keyboard, and with the mouse – a click does what the key or
//! the row under it does, the wheel moves like the arrow keys; `m` hands the mouse back to the terminal (to select
//! text). It works through the workspace of `uflosc-service` only, like every other interface.

use ratatui::{
    Frame,
    crossterm::{
        event::{
            self, DisableMouseCapture, EnableMouseCapture, Event, KeyCode, KeyEvent, KeyEventKind, MouseButton,
            MouseEvent, MouseEventKind,
        },
        execute,
    },
    layout::{Constraint, Layout, Position, Rect},
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Block, List, ListItem, ListState, Paragraph},
};

use uflosc_core::{Arch, Change, System, Vm};
use uflosc_service::{Actor, Workspace, new_id, now_ms};

/// Why the interface ended with an error.
#[derive(Debug, thiserror::Error)]
pub enum TuiError {
    /// The terminal.
    #[error("terminal: {0}")]
    Terminal(#[from] std::io::Error),
}

/// The actions at the bottom, each with its key – clickable as well.
const ACTIONS: [(char, &str); 4] = [('a', "add"), ('d', "delete"), ('m', "mouse"), ('q', "quit")];

/// The machines, by name – in the order they are shown.
fn vms(workspace: &Workspace) -> Vec<&Vm> {
    let mut vms: Vec<_> = workspace.cloud().vms.values().collect();
    vms.sort_by(|a, b| a.name.cmp(&b.name));
    vms
}

/// A machine as one line: its name, size, addresses and whether its agent is there.
fn line(workspace: &Workspace, vm: &Vm) -> String {
    let guest = workspace.cloud().guests.values().find(|guest| guest.vm.as_ref() == Some(&vm.id));
    let state = match guest.map(|guest| workspace.presence().get(&guest.id)) {
        None => "planned",
        Some(Some(presence)) if presence.online(now_ms()) => "online",
        Some(_) => "offline",
    };
    let addresses: Vec<_> = vm.interfaces.iter().map(|interface| interface.address.to_string()).collect();
    let (cpus, memory, disk) = (vm.cpus, vm.memory_mib, vm.disk_gib);
    format!("{:<20} {state:<8} {cpus} CPU  {memory} MiB  {disk} GiB  {}", vm.name, addresses.join(" "))
}

/// The state of the interface; drawing it is [`draw`], changing it [`App::key`] and [`App::mouse`].
#[derive(Debug)]
pub struct App<'a> {
    workspace: &'a mut Workspace,
    selected: Option<usize>,
    /// The name being typed, while adding.
    input: Option<String>,
    message: String,
    /// Whether the interface has the mouse.
    pub mouse: bool,
    /// Whether to end.
    pub quit: bool,
    /// Where the last frame put the list and the actions, for clicks.
    list: Rect,
    actions: Vec<(Rect, char)>,
}

impl<'a> App<'a> {
    /// The interface on a workspace.
    pub fn new(workspace: &'a mut Workspace) -> Self {
        let selected = (!workspace.cloud().vms.is_empty()).then_some(0);
        App {
            workspace,
            selected,
            input: None,
            message: String::new(),
            mouse: true,
            quit: false,
            list: Rect::default(),
            actions: Vec::new(),
        }
    }

    /// Handles a key.
    pub fn key(&mut self, key: KeyEvent) {
        if let Some(input) = &mut self.input {
            match key.code {
                KeyCode::Enter => {
                    let text = std::mem::take(input);
                    self.input = None;
                    self.add(text.trim());
                }
                KeyCode::Esc => self.input = None,
                KeyCode::Backspace => {
                    input.pop();
                }
                KeyCode::Char(c) => input.push(c),
                _ => {}
            }
            return;
        }
        let count = self.workspace.cloud().vms.len();
        match key.code {
            KeyCode::Char('q') | KeyCode::Esc => self.quit = true,
            KeyCode::Char('a') => self.input = Some(String::new()),
            KeyCode::Char('m') => self.mouse = !self.mouse,
            KeyCode::Char('d') | KeyCode::Delete => self.delete(),
            KeyCode::Down if count > 0 => self.selected = Some(self.selected.map_or(0, |s| (s + 1).min(count - 1))),
            KeyCode::Up if count > 0 => self.selected = Some(self.selected.map_or(0, |s| s.saturating_sub(1))),
            _ => {}
        }
    }

    /// Handles the mouse.
    pub fn mouse(&mut self, event: MouseEvent) {
        let at = Position::new(event.column, event.row);
        match event.kind {
            MouseEventKind::ScrollDown => self.key(KeyCode::Down.into()),
            MouseEventKind::ScrollUp => self.key(KeyCode::Up.into()),
            MouseEventKind::Down(MouseButton::Left) => {
                if let Some(&(_, key)) = self.actions.iter().find(|(area, _)| area.contains(at)) {
                    self.key(KeyCode::Char(key).into());
                } else if self.input.is_none() && self.list.contains(at) {
                    let row = usize::from(at.y - self.list.y).checked_sub(1);
                    if let Some(row) = row.filter(|row| *row < self.workspace.cloud().vms.len()) {
                        self.selected = Some(row);
                    }
                }
            }
            _ => {}
        }
    }

    /// Plans a small NixOS machine of this computer's architecture; the rest is set in the designer.
    fn add(&mut self, name: &str) {
        let vm = Vm {
            id: new_id(),
            name: name.to_owned(),
            system: System::Nixos,
            arch: Arch::here().unwrap_or(Arch::X86_64),
            cpus: 2,
            memory_mib: 2048,
            disk_gib: 20,
            host: None,
            interfaces: Vec::new(),
            ssh_keys: Vec::new(),
            recipe: None,
            power: None,
            ways: vec![],
            ports: vec![],
            leaves_through: None,
        };
        match self.workspace.set_vm(&Actor::local(), vm, &[]) {
            Ok(vm) => {
                self.message = format!("planned {}", vm.name);
                self.selected = vms(self.workspace).iter().position(|other| other.id == vm.id);
            }
            Err(error) => self.message = error.to_string(),
        }
    }

    fn delete(&mut self) {
        let Some(at) = self.selected else { return };
        let Some(vm) = vms(self.workspace).get(at).map(|&vm| vm.clone()) else { return };
        match self.workspace.change(&Actor::local(), Change::VmRemoved { id: vm.id }) {
            Ok(()) => self.message = format!("deleted {}", vm.name),
            Err(error) => self.message = error.to_string(),
        }
        let count = self.workspace.cloud().vms.len();
        self.selected = (count > 0).then(|| at.min(count - 1));
    }
}

/// Draws the interface and remembers where the clickable parts are.
pub fn draw(frame: &mut Frame, app: &mut App) {
    let [list, input, bar] =
        Layout::vertical([Constraint::Min(3), Constraint::Length(3), Constraint::Length(1)]).areas(frame.area());
    let rows: Vec<ListItem> = vms(app.workspace).iter().map(|vm| ListItem::new(line(app.workspace, vm))).collect();
    let mut state = ListState::default().with_selected(app.selected);
    let highlight = Style::default().add_modifier(Modifier::REVERSED);
    frame.render_stateful_widget(
        List::new(rows).block(Block::bordered().title(" uflosc – machines ")).highlight_style(highlight),
        list,
        &mut state,
    );
    app.list = list;
    let text = match &app.input {
        Some(input) => format!("name: {input}▏ (Enter adds, Esc cancels)"),
        None => app.message.clone(),
    };
    frame.render_widget(Paragraph::new(text).block(Block::bordered()), input);
    app.actions.clear();
    let mut spans = Vec::new();
    let mut x = bar.x;
    for (key, label) in ACTIONS {
        let label = if key == 'm' && !app.mouse { "mouse off" } else { label };
        let text = format!(" {key} {label} ");
        let width = text.chars().count() as u16;
        app.actions.push((Rect::new(x, bar.y, width, 1), key));
        spans.push(Span::styled(text, highlight));
        spans.push(Span::raw(" "));
        x += width + 1;
    }
    frame.render_widget(Line::from(spans), bar);
}

/// Runs the terminal interface on a workspace until it is left.
pub fn run(workspace: &mut Workspace) -> Result<(), TuiError> {
    let mut app = App::new(workspace);
    let mut terminal = ratatui::try_init()?;
    let mut mouse = false;
    let result = (|| -> Result<(), TuiError> {
        while !app.quit {
            if app.mouse != mouse {
                mouse = app.mouse;
                if mouse {
                    execute!(std::io::stdout(), EnableMouseCapture)?;
                } else {
                    execute!(std::io::stdout(), DisableMouseCapture)?;
                }
            }
            terminal.draw(|frame| draw(frame, &mut app))?;
            match event::read()? {
                Event::Key(key) if key.kind == KeyEventKind::Press => app.key(key),
                Event::Mouse(event) if app.mouse => app.mouse(event),
                _ => {}
            }
        }
        Ok(())
    })();
    if mouse {
        let _ = execute!(std::io::stdout(), DisableMouseCapture);
    }
    ratatui::restore();
    result
}

#[cfg(test)]
mod tests {
    use ratatui::{Terminal, backend::TestBackend, crossterm::event::KeyModifiers};

    use super::*;

    fn click(column: u16, row: u16) -> MouseEvent {
        MouseEvent { kind: MouseEventKind::Down(MouseButton::Left), column, row, modifiers: KeyModifiers::NONE }
    }

    #[test]
    fn keys_and_clicks_do_the_same() {
        let mut workspace = Workspace::new();
        let mut app = App::new(&mut workspace);
        let mut terminal = Terminal::new(TestBackend::new(40, 12)).unwrap();
        terminal.draw(|frame| draw(frame, &mut app)).unwrap();
        // Click "a add", type, Enter.
        app.mouse(click(1, 11));
        for c in "tea".chars() {
            app.key(KeyCode::Char(c).into());
        }
        app.key(KeyCode::Enter.into());
        app.key(KeyCode::Char('a').into());
        for c in "milk".chars() {
            app.key(KeyCode::Char(c).into());
        }
        app.key(KeyCode::Enter.into());
        assert_eq!(app.selected, Some(0), "sorted by name");
        terminal.draw(|frame| draw(frame, &mut app)).unwrap();
        app.mouse(click(3, 2));
        assert_eq!(app.selected, Some(1));
        app.key(KeyCode::Char('d').into());
        assert_eq!(vms(app.workspace).iter().map(|vm| vm.name.as_str()).collect::<Vec<_>>(), ["milk"]);
        app.mouse(click(39, 11));
        assert!(!app.quit, "nothing there");
        app.mouse(click(30, 11));
        assert!(app.quit, "q quit");
    }
}
