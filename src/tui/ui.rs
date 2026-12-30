use ratatui::{
    Frame,
    layout::{Constraint, Direction, Layout, Margin, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Paragraph, Scrollbar, ScrollbarOrientation, ScrollbarState, Wrap},
};

use super::app::{App, Pane, Prompt, RunStatus, StepStatus};

/// The narrowest and widest the step list is allowed to be, as columns and as
/// a share of the screen: wide enough for a monorepo's `package#step` names,
/// never so wide the output has no room.
const LIST_MIN: u16 = 24;
const LIST_MAX_PERCENT: u16 = 40;
/// How wide the list is when it has been narrowed: a status and the end of a
/// name, which is the part that tells one package's steps apart.
const LIST_NARROW: u16 = 18;

pub fn render(f: &mut Frame, app: &mut App) {
    let area = f.area();
    let banner_rows = app.banner.as_ref().map_or(0, |b| {
        // Wrapped to the screen, plus its border.
        let width = area.width.saturating_sub(4).max(1) as usize;
        (b.chars().count().div_ceil(width) as u16).clamp(1, 4) + 2
    });
    // What's left for the steps never drops below a few rows, however long the
    // question: that it stays usable is the point of a banner.
    let prompt_rows = prompt_rows(app, area).min(area.height.saturating_sub(5));

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),           // header
            Constraint::Length(prompt_rows), // a waiting question, if any
            Constraint::Length(banner_rows), // warning banner, if any
            Constraint::Min(3),              // steps + output
            Constraint::Length(1),           // help bar
        ])
        .split(area);

    render_header(f, chunks[0], app);
    render_prompt(f, chunks[1], app);
    if app.selecting {
        // Just the text: a drag across the screen copies nothing else.
        let body = chunks[2].union(chunks[3]);
        render_logs(f, body, app);
        render_help(f, chunks[4], app);
        return;
    }
    if let Some(message) = &app.banner {
        let banner = Paragraph::new(message.as_str())
            .wrap(Wrap { trim: true })
            .style(Style::default().fg(Color::Yellow))
            .block(
                Block::default()
                    .borders(Borders::ALL)
                    .border_style(Style::default().fg(Color::Yellow)),
            );
        f.render_widget(banner, chunks[2]);
    }
    render_body(f, chunks[3], app);
    render_help(f, chunks[4], app);
    if let Some(selection) = &app.selection {
        selection.highlight(f.buffer_mut());
    }
}

/// How many rows the question takes: one until it is opened, and enough for the
/// whole of it after.
fn prompt_rows(app: &App, area: Rect) -> u16 {
    if app.prompts.is_empty() {
        return 0;
    }
    if !app.prompt_open {
        return 1;
    }
    let inner = area.width.saturating_sub(2).max(1) as usize;
    let lines = prompt_lines(app);
    lines
        .iter()
        .map(|l| l.width().max(1).div_ceil(inner) as u16)
        .sum::<u16>()
        + 2
}

/// The question waiting at the front of the queue, as one row of the screen. It
/// doesn't take the keyboard until somebody opens it.
fn prompt_summary(app: &App) -> String {
    let Some(prompt) = app.prompts.front() else {
        return String::new();
    };
    let mut about: Vec<String> = Vec::new();
    let question = match prompt {
        Prompt::Input { pending, .. } => {
            about.push(pending.step.clone());
            if let Some(left) = remaining(pending.deadline.as_deref()) {
                about.push(format!("{left} left"));
            }
            format!("❓ {}", pending.prompt)
        }
        Prompt::Choice { step, message, .. } => {
            about.push(step.clone());
            format!("⚠ {message}")
        }
    };
    let waiting = app.prompts.len() - 1;
    if waiting > 0 {
        about.push(format!("{waiting} more"));
    }
    format!(
        " {question}  ({})  ·  a or click to answer",
        about.join(" · ")
    )
}

/// The question in the banner: one row, or the whole of it once opened.
fn render_prompt(f: &mut Frame, area: Rect, app: &mut App) {
    app.prompt_area = area;
    if app.prompts.is_empty() || area.height == 0 {
        return;
    }
    if !app.prompt_open {
        let style = Style::default()
            .fg(Color::Black)
            .bg(Color::Yellow)
            .add_modifier(Modifier::BOLD);
        f.render_widget(Paragraph::new(prompt_summary(app)).style(style), area);
        return;
    }
    let title = match app.prompts.front() {
        Some(Prompt::Input { pending, .. }) => format!(" ❓ {} asks ", pending.step),
        Some(Prompt::Choice { step, .. }) => format!(" ⚠ {step} needs a fix chosen "),
        None => String::new(),
    };
    f.render_widget(
        Paragraph::new(prompt_lines(app))
            .wrap(Wrap { trim: false })
            .block(
                Block::default()
                    .title(title)
                    .borders(Borders::ALL)
                    .border_style(Style::default().fg(Color::Yellow)),
            ),
        area,
    );
}

/// The question at the front of the queue, in full.
fn prompt_lines(app: &App) -> Vec<Line<'static>> {
    let Some(prompt) = app.prompts.front() else {
        return Vec::new();
    };
    let bold = Style::default()
        .fg(Color::White)
        .add_modifier(Modifier::BOLD);
    let faint = Style::default().fg(Color::DarkGray);
    let mut lines: Vec<Line> = Vec::new();
    match prompt {
        Prompt::Input { pending, typed } => {
            lines.push(Line::styled(pending.prompt.clone(), bold));
            if let Some(details) = &pending.details {
                lines.extend(details.lines().map(|l| Line::styled(l.to_string(), faint)));
            }
            let shown = match (pending.enter, pending.yes_no, pending.secret) {
                (true, _, _) => "⏎ continue".to_string(),
                (false, true, _) => match pending.default.as_deref() {
                    Some("y") => "[Y/n]".to_string(),
                    Some("n") => "[y/N]".to_string(),
                    _ => "[y/n]".to_string(),
                },
                (false, false, true) => "•".repeat(typed.chars().count()),
                (false, false, false) => typed.clone(),
            };
            let mut field = vec![Span::styled("› ", Style::default().fg(Color::Yellow))];
            field.push(Span::styled(shown, Style::default().fg(Color::White)));
            if !pending.enter && !pending.yes_no {
                field.push(Span::styled("▏", Style::default().fg(Color::Yellow)));
            }
            lines.push(Line::from(field));
            let mut hints: Vec<String> = Vec::new();
            match (&pending.default, pending.enter) {
                (_, true) => hints.push("Enter to continue".into()),
                (Some(default), false) => hints.push(match pending.secret {
                    true => "Enter for the default".into(),
                    false => format!("Enter for '{default}'"),
                }),
                (None, false) => {}
            }
            if let Some(left) = remaining(pending.deadline.as_deref()) {
                hints.push(format!("{left} left"));
            }
            if let Some(var) = &pending.env {
                hints.push(format!("set {var} to skip this"));
            }
            hints.push("Esc to come back to it later".into());
            lines.push(Line::styled(hints.join(" · "), faint));
        }
        Prompt::Choice {
            message,
            options,
            selected,
            ..
        } => {
            lines.push(Line::styled(message.clone(), bold));
            for (i, option) in options.iter().enumerate() {
                let style = match i == *selected {
                    true => Style::default().fg(Color::Black).bg(Color::Yellow),
                    false => Style::default().fg(Color::Gray),
                };
                lines.push(Line::styled(format!(" [{i}] {option} "), style));
            }
            lines.push(Line::styled(
                "↑↓ or a number to pick · Enter to run it · Esc to come back to it later",
                faint,
            ));
        }
    }
    let waiting = app.prompts.len() - 1;
    if waiting > 0 {
        lines.push(Line::styled(
            format!("{waiting} more waiting after this"),
            faint,
        ));
    }
    lines
}

/// How long until an RFC 3339 `deadline`, as the prompt's countdown shows it.
fn remaining(deadline: Option<&str>) -> Option<String> {
    let at = chrono::DateTime::parse_from_rfc3339(deadline?).ok()?;
    let left = (at.with_timezone(&chrono::Utc) - chrono::Utc::now())
        .to_std()
        .unwrap_or_default();
    Some(crate::run::input::clock(left))
}

fn render_header(f: &mut Frame, area: Rect, app: &App) {
    let (word, color) = match (&app.run.status, app.finished) {
        (RunStatus::Failed(_), _) => ("failed", Color::Red),
        (RunStatus::Succeeded, _) if app.failed() => ("failed", Color::Red),
        (RunStatus::Succeeded, _) => ("succeeded", Color::Green),
        (RunStatus::Running, true) => ("stopped", Color::Red),
        (RunStatus::Running, false) if app.stopping => ("stopping…", Color::Yellow),
        (RunStatus::Running, false) => ("running", Color::Yellow),
    };
    let mut spans = vec![
        Span::styled(
            " 🍞 ciabatta ",
            Style::default()
                .fg(Color::Yellow)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            app.run.name.clone(),
            Style::default()
                .fg(Color::White)
                .add_modifier(Modifier::BOLD),
        ),
        Span::raw("  "),
        Span::styled(word, Style::default().fg(color)),
        Span::styled(
            format!(
                "  ·  {}/{} steps  ·  {}",
                app.settled(),
                app.steps.len(),
                crate::runner::elapsed(app.run.elapsed())
            ),
            Style::default().fg(Color::DarkGray),
        ),
    ];
    if app.dry_run {
        spans.push(Span::styled(
            "  DRY-RUN",
            Style::default()
                .fg(Color::Yellow)
                .add_modifier(Modifier::BOLD),
        ));
    }
    f.render_widget(Paragraph::new(Line::from(spans)), area);
}

fn render_body(f: &mut Frame, area: Rect, app: &mut App) {
    let chunks = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Length(list_width(app, area.width)),
            Constraint::Min(10),
        ])
        .split(area);

    render_steps(f, chunks[0], app);
    render_logs(f, chunks[1], app);
}

/// As wide as the longest name with its emoji and clock, within bounds.
fn list_width(app: &App, screen: u16) -> u16 {
    if app.narrow {
        return LIST_NARROW;
    }
    let longest = std::iter::once(app.run.name.chars().count())
        .chain(app.steps.iter().map(|s| s.name.chars().count()))
        .max()
        .unwrap_or(0) as u16;
    // Border, space, emoji, space, name, space, clock, scrollbar.
    let wanted = longest.saturating_add(16);
    let most = (screen * LIST_MAX_PERCENT / 100).max(LIST_MIN);
    wanted.clamp(LIST_MIN, most)
}

fn render_steps(f: &mut Frame, area: Rect, app: &mut App) {
    let title = match app.narrow {
        true => " Steps ".to_string(),
        false => format!(" Steps · {} ", app.sort.word()),
    };
    let block = Block::default()
        .title(title)
        .borders(Borders::ALL)
        .border_style(Style::default().fg(Color::Cyan));
    let inner = block.inner(area);
    f.render_widget(block, area);
    app.list_area = inner;

    let rows = inner.height as usize;
    if rows == 0 {
        return;
    }
    // Scroll the list only as far as it takes to keep the selection in view.
    if app.selected < app.list_offset {
        app.list_offset = app.selected;
    } else if app.selected >= app.list_offset + rows {
        app.list_offset = app.selected + 1 - rows;
    }
    app.list_offset = app.list_offset.min(app.entries().saturating_sub(rows));

    let width = inner.width.saturating_sub(1) as usize; // room for the scrollbar
    for row in 0..rows {
        let index = app.list_offset + row;
        if index >= app.entries() {
            break;
        }
        // Narrow, the name gets the clock's room, and keeps its end.
        let fit = |name: &str| match app.narrow {
            true => truncate_start(name, width.saturating_sub(4)),
            false => name.to_string(),
        };
        let line = if index == 0 {
            entry_line(
                run_emoji(app),
                &fit(&app.run.name),
                (!app.narrow).then(|| app.run.elapsed()),
                Style::default().add_modifier(Modifier::BOLD),
                width,
            )
        } else {
            let step = app.listed(index - 1);
            entry_line(
                step.status.emoji(),
                &fit(&step.name),
                step.elapsed().filter(|_| !app.narrow),
                name_style(step.status),
                width,
            )
        };
        let line = if index == app.selected {
            line.style(Style::default().bg(Color::DarkGray))
        } else {
            line
        };
        f.render_widget(
            Paragraph::new(line),
            Rect {
                x: inner.x,
                y: inner.y + row as u16,
                width: inner.width.saturating_sub(1),
                height: 1,
            },
        );
    }

    if app.entries() > rows {
        scrollbar(
            f,
            area,
            app.entries().saturating_sub(rows),
            app.list_offset,
            rows,
        );
    }
}

/// A scrollbar down the right-hand border of `area`. ratatui panics on an
/// empty track, which a small enough terminal produces, so that's skipped.
fn scrollbar(f: &mut Frame, area: Rect, content: usize, position: usize, viewport: usize) {
    let track = area.inner(Margin {
        vertical: 1,
        horizontal: 0,
    });
    if track.width == 0 || track.height == 0 {
        return;
    }
    let mut state = ScrollbarState::new(content)
        .position(position)
        .viewport_content_length(viewport);
    f.render_stateful_widget(
        Scrollbar::new(ScrollbarOrientation::VerticalRight)
            .begin_symbol(None)
            .end_symbol(None),
        track,
        &mut state,
    );
}

/// One row of the list: emoji, name (cut short with … if it must be), and the
/// clock right-aligned.
fn entry_line(
    emoji: &str,
    name: &str,
    elapsed: Option<std::time::Duration>,
    style: Style,
    width: usize,
) -> Line<'static> {
    let clock = elapsed.map(crate::runner::elapsed).unwrap_or_default();
    // " " + emoji (2 columns) + " " before the name; " " + clock after it.
    let fixed = 4 + if clock.is_empty() { 0 } else { clock.len() + 1 };
    let room = width.saturating_sub(fixed);
    let name = truncate(name, room);
    let pad = room.saturating_sub(name.chars().count());
    let mut spans = vec![
        Span::raw(format!(" {emoji} ")),
        Span::styled(name, style),
        Span::raw(" ".repeat(pad)),
    ];
    if !clock.is_empty() {
        spans.push(Span::styled(
            format!(" {clock}"),
            Style::default().fg(Color::DarkGray),
        ));
    }
    Line::from(spans)
}

fn truncate(text: &str, width: usize) -> String {
    if text.chars().count() <= width {
        return text.to_string();
    }
    if width == 0 {
        return String::new();
    }
    let mut cut: String = text.chars().take(width - 1).collect();
    cut.push('…');
    cut
}

/// [`truncate`] from the other end.
fn truncate_start(text: &str, width: usize) -> String {
    let count = text.chars().count();
    if count <= width {
        return text.to_string();
    }
    if width == 0 {
        return String::new();
    }
    let kept: String = text.chars().skip(count + 1 - width).collect();
    format!("…{kept}")
}

fn run_emoji(app: &App) -> &'static str {
    match &app.run.status {
        RunStatus::Failed(_) => "❌",
        RunStatus::Succeeded if app.failed() => "❌",
        RunStatus::Succeeded => "✅",
        RunStatus::Running if app.finished => "⛔",
        RunStatus::Running => "🍞",
    }
}

fn name_style(status: StepStatus) -> Style {
    let color = match status {
        StepStatus::Failed => Color::Red,
        StepStatus::Warned | StepStatus::Asking => Color::Yellow,
        s if s.is_active() => Color::White,
        StepStatus::Pending | StepStatus::NotRun | StepStatus::NotNeeded => Color::DarkGray,
        _ => Color::Gray,
    };
    let style = Style::default().fg(color);
    if status.is_active() {
        style.add_modifier(Modifier::BOLD)
    } else {
        style
    }
}

fn render_logs(f: &mut Frame, area: Rect, app: &mut App) {
    let mut title = match app.selected_step() {
        _ if app.pane == Pane::Env => " .env · the environment this run resolved".to_string(),
        Some(step) => {
            let mut t = format!(
                " {} {} · {}",
                step.status.emoji(),
                step.name,
                step.status.word()
            );
            if let Some(d) = step.elapsed() {
                t.push_str(&format!(" · {}", crate::runner::elapsed(d)));
            }
            t
        }
        None => format!(" {} {} · all output", run_emoji(app), app.run.name),
    };

    // Borders and a scrollbar, unless the text is being selected.
    let (inner_width, height) = match app.selecting {
        true => (area.width as usize, area.height as usize),
        false => (
            area.width.saturating_sub(3) as usize,
            area.height.saturating_sub(2) as usize,
        ),
    };

    // Each wrapped segment is one row, so scrolling counts what's on screen.
    let logs = app.selected_logs();
    let heights: Vec<usize> = logs.iter().map(|l| rows_in(l, inner_width)).collect();
    let total: usize = heights.iter().sum();
    let most = total.saturating_sub(height);
    app.saw_rows(total);
    // Scrolled further than there is to scroll: hold at the top.
    if let Some(n) = app.scroll
        && n > most
    {
        app.scroll = if most == 0 { None } else { Some(most) };
    }
    let back = app.scroll.unwrap_or(0);
    let start = most - back;

    if back > 0 {
        title.push_str(&format!(" · ↑{back} (f to follow)"));
    }
    title.push(' ');

    let empty = total == 0;
    // Only the lines on screen are styled: a long log is redrawn many times a
    // second, and nearly all of it is out of sight.
    let mut above = start;
    let mut visible: Vec<Line> = Vec::with_capacity(height);
    for (line, rows) in app.selected_logs().iter().zip(heights) {
        if above >= rows {
            above -= rows;
            continue;
        }
        if visible.len() >= height {
            break;
        }
        visible.extend(log_rows(line, inner_width).into_iter().skip(above));
        above = 0;
    }
    visible.truncate(height);
    let body = if empty {
        let note = match app.selected_step().map(|s| s.status) {
            Some(StepStatus::Pending) => "Waiting for what it needs.",
            Some(StepStatus::NotRun) => "Never started.",
            Some(_) => "No output.",
            None => "Starting…",
        };
        Paragraph::new(Line::styled(note, Style::default().fg(Color::DarkGray)))
    } else {
        Paragraph::new(visible)
    };
    if app.selecting {
        f.render_widget(body, area);
        return;
    }
    // Inside the border and short of the scrollbar column: a drag that strays
    // onto either shouldn't copy the line-drawing characters.
    app.log_area = Rect::new(area.x + 1, area.y + 1, inner_width as u16, height as u16);
    f.render_widget(
        body.block(
            Block::default()
                .title(title)
                .borders(Borders::ALL)
                .border_style(Style::default().fg(Color::Cyan)),
        ),
        area,
    );

    if total > height {
        scrollbar(f, area, most, start, height);
    }
}

fn log_style(line: &str) -> Style {
    // Not `[stderr]`: tools log progress and warnings there as a matter of
    // course, and a step's output is no more an error for having used it. The
    // step's outcome says whether something went wrong.
    if line.starts_with('✗') || line.contains("error") || line.contains("Error") {
        Style::default().fg(Color::Red)
    } else if line.starts_with("[dry-run]") || line.starts_with('⚑') || line.starts_with('⚠') {
        // ⚑ marks a custom argument from `...`: for this run only.
        Style::default().fg(Color::Yellow)
    } else if line.starts_with('▶') || line.starts_with('✓') {
        Style::default().fg(Color::Green)
    } else if line.starts_with('+') || line.starts_with('$') {
        Style::default().fg(Color::Cyan)
    } else if line.starts_with("cache:") || line.starts_with('⊘') {
        Style::default().fg(Color::DarkGray)
    } else {
        Style::default().fg(Color::Gray)
    }
}

/// One line of output as the rows it is drawn on: in its own colours if it came
/// with any, and otherwise in one that says what kind of line it is.
fn log_rows(line: &str, width: usize) -> Vec<Line<'static>> {
    if line.contains('\x1b') {
        return ansi_rows(line, width);
    }
    let style = log_style(line);
    wrap_line(line, width)
        .into_iter()
        .map(|row| Line::styled(row, style))
        .collect()
}

/// How many rows [`log_rows`] makes of a line. Asked of every line of the log
/// on every frame, so it only counts.
fn rows_in(line: &str, width: usize) -> usize {
    let mut seen = 0;
    let mut rest = line;
    while let Some(at) = rest.find('\x1b') {
        seen += rest[..at].chars().count();
        rest = &rest[at + 1..];
        if let Some(escape) = rest.strip_prefix('[') {
            rest = match escape.find(|c| ('@'..='~').contains(&c)) {
                Some(end) => &escape[end + 1..],
                None => "",
            };
        }
    }
    seen += rest.chars().count();
    seen.div_ceil(width.max(1)).max(1)
}

/// Walk a line's visible characters, each with the codes of any SGR escapes
/// since the last. Other CSI escapes are skipped.
fn each_visible(line: &str, mut visit: impl FnMut(char, &[String])) {
    let mut chars = line.chars().peekable();
    let mut pending: Vec<String> = Vec::new();
    while let Some(c) = chars.next() {
        if c != '\x1b' {
            visit(c, &pending);
            pending.clear();
            continue;
        }
        if chars.next_if_eq(&'[').is_none() {
            continue;
        }
        let mut params = String::new();
        // Parameters and intermediates, up to the byte that ends the escape.
        for c in chars.by_ref() {
            if ('@'..='~').contains(&c) {
                if c == 'm' {
                    pending.push(std::mem::take(&mut params));
                }
                break;
            }
            params.push(c);
        }
    }
}

/// The colours in force at one point of a line.
#[derive(Default, Clone, Copy)]
struct Sgr {
    fg: Option<Color>,
    bg: Option<Color>,
    dim: bool,
    modifiers: Modifier,
}

impl Sgr {
    /// Apply one escape's codes. Any this doesn't know changes nothing.
    fn apply(&mut self, params: &str) {
        let mut codes = params.split(';');
        while let Some(code) = codes.next() {
            // `38:2::r:g:b` and `4:3` carry their arguments with them.
            let mut parts = code.split(':');
            let number = |s: &str| s.parse::<u16>().unwrap_or(0);
            match number(parts.next().unwrap_or("")) {
                0 => *self = Sgr::default(),
                1 => self.modifiers |= Modifier::BOLD,
                2 => self.dim = true,
                3 => self.modifiers |= Modifier::ITALIC,
                4 => self.modifiers |= Modifier::UNDERLINED,
                7 => self.modifiers |= Modifier::REVERSED,
                9 => self.modifiers |= Modifier::CROSSED_OUT,
                22 => {
                    self.dim = false;
                    self.modifiers -= Modifier::BOLD;
                }
                23 => self.modifiers -= Modifier::ITALIC,
                24 => self.modifiers -= Modifier::UNDERLINED,
                27 => self.modifiers -= Modifier::REVERSED,
                29 => self.modifiers -= Modifier::CROSSED_OUT,
                n @ 30..=37 => self.fg = Some(ansi_colour(n - 30, false)),
                n @ 90..=97 => self.fg = Some(ansi_colour(n - 90, true)),
                39 => self.fg = None,
                n @ 40..=47 => self.bg = Some(ansi_colour(n - 40, false)),
                n @ 100..=107 => self.bg = Some(ansi_colour(n - 100, true)),
                49 => self.bg = None,
                // 58 colours the underline, which isn't drawn, but its
                // arguments still have to be stepped over.
                n @ (38 | 48 | 58) => {
                    let colour = match code.contains(':') {
                        true => {
                            let given: Vec<&str> = parts.collect();
                            // The colour space before r:g:b is optional.
                            match given.as_slice() {
                                ["5", index] => extended("5", &[*index]),
                                ["2", rgb @ ..] if rgb.len() >= 3 => {
                                    let from = usize::from(rgb.len() > 3);
                                    extended("2", &rgb[from..])
                                }
                                _ => None,
                            }
                        }
                        false => {
                            let kind = codes.next().unwrap_or("");
                            let count = match kind {
                                "5" => 1,
                                "2" => 3,
                                _ => 0,
                            };
                            extended(kind, &codes.by_ref().take(count).collect::<Vec<_>>())
                        }
                    };
                    match n {
                        38 => self.fg = colour.or(self.fg),
                        48 => self.bg = colour.or(self.bg),
                        _ => {}
                    }
                }
                _ => {}
            }
        }
    }

    fn style(self) -> Style {
        // Dim is drawn dark grey, as the TUI draws everything faint, unless it
        // is dimming a colour.
        let fg = self.fg.unwrap_or(match self.dim {
            true => Color::DarkGray,
            false => Color::Gray,
        });
        let mut style = Style::default().fg(fg).add_modifier(self.modifiers);
        if self.dim && self.fg.is_some() {
            style = style.add_modifier(Modifier::DIM);
        }
        match self.bg {
            Some(bg) => style.bg(bg),
            None => style,
        }
    }
}

/// A 256-colour (`5`, an index) or truecolour (`2`, red, green and blue) code.
fn extended(kind: &str, args: &[&str]) -> Option<Color> {
    let args: Vec<u8> = args.iter().filter_map(|a| a.parse().ok()).collect();
    match (kind, args.as_slice()) {
        ("5", [index, ..]) => Some(Color::Indexed(*index)),
        ("2", [r, g, b, ..]) => Some(Color::Rgb(*r, *g, *b)),
        _ => None,
    }
}

/// A line carrying SGR colour escapes, as styled rows no wider than `width`.
///
/// Any other escape is dropped rather than drawn, since an escape on screen is
/// garbage and also throws the wrapping off.
pub(super) fn ansi_rows(line: &str, width: usize) -> Vec<Line<'static>> {
    let plain = Sgr::default().style();
    let mut sgr = Sgr::default();
    let mut cells: Vec<(char, Style)> = Vec::new();
    each_visible(line, |c, escapes| {
        for params in escapes {
            sgr.apply(params);
        }
        cells.push((c, sgr.style()));
    });

    let chunks: Vec<&[(char, Style)]> = match cells.is_empty() {
        true => vec![&[]],
        false => cells.chunks(width.max(1)).collect(),
    };
    chunks
        .into_iter()
        .map(|chunk| {
            let mut spans: Vec<Span<'static>> = Vec::new();
            let mut run = String::new();
            let mut current = plain;
            for &(c, s) in chunk {
                if s != current && !run.is_empty() {
                    spans.push(Span::styled(std::mem::take(&mut run), current));
                }
                current = s;
                run.push(c);
            }
            if !run.is_empty() {
                spans.push(Span::styled(run, current));
            }
            Line::from(spans)
        })
        .collect()
}

fn ansi_colour(index: u16, bright: bool) -> Color {
    match (index, bright) {
        (0, false) => Color::Black,
        (1, false) => Color::Red,
        (2, false) => Color::Green,
        (3, false) => Color::Yellow,
        (4, false) => Color::Blue,
        (5, false) => Color::Magenta,
        (6, false) => Color::Cyan,
        (7, false) => Color::Gray,
        (0, true) => Color::DarkGray,
        (1, true) => Color::LightRed,
        (2, true) => Color::LightGreen,
        (3, true) => Color::LightYellow,
        (4, true) => Color::LightBlue,
        (5, true) => Color::LightMagenta,
        (6, true) => Color::LightCyan,
        _ => Color::White,
    }
}

/// Split `line` into segments no wider than `width` characters. Returns at
/// least one segment (possibly empty) so blank log lines are preserved.
fn wrap_line(line: &str, width: usize) -> Vec<String> {
    if width == 0 || line.chars().count() <= width {
        return vec![line.to_string()];
    }
    let chars: Vec<char> = line.chars().collect();
    chars
        .chunks(width)
        .map(|chunk| chunk.iter().collect())
        .collect()
}

fn render_help(f: &mut Frame, area: Rect, app: &App) {
    let state = if app.stopping && !app.finished {
        "Stopping the run — [q] again to leave now.  "
    } else if app.finished && !app.succeeded() {
        "Finished with failures — [q] to close.  "
    } else if app.finished && !app.browsing {
        "All done — closing shortly, any key to stay.  "
    } else if app.finished {
        "All done — [q] to close.  "
    } else {
        ""
    };
    let answer = match app.prompts.is_empty() {
        true => "",
        false => "a answer · ",
    };
    // Just copied: say so for a few seconds, in place of the key list.
    if let Some((note, at)) = &app.notice
        && at.elapsed() < std::time::Duration::from_secs(3)
        && !app.prompt_open
    {
        f.render_widget(
            Paragraph::new(format!(" {state}{note}")).style(Style::default().fg(Color::Green)),
            area,
        );
        return;
    }
    let help = match (app.prompt_open, app.pane) {
        (true, _) => format!(" {state}Answering a question · Esc for later · Ctrl-C stops the run"),
        (false, _) if app.selecting => {
            format!(" {answer}Selecting — drag to select, then copy as usual · ↑↓ scroll · c back")
        }
        (false, Pane::Env) => {
            format!(
                " {state}{answer}e back to output · wheel scrolls · drag copies · c plain text · q quit"
            )
        }
        (false, Pane::Output) => format!(
            " {state}{answer}↑↓ or click step · wheel scrolls · drag copies · c plain text · f follow · s sort · w width · \
             n next failure · e .env · q quit"
        ),
    };
    f.render_widget(
        Paragraph::new(help).style(Style::default().fg(Color::DarkGray)),
        area,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_names_are_cut_with_an_ellipsis() {
        assert_eq!(truncate("compile", 10), "compile");
        assert_eq!(truncate("packages/api#compile", 8), "package…");
        assert_eq!(truncate("x", 0), "");
    }

    #[test]
    fn the_list_fits_its_names_within_bounds() {
        let app = App::new("build", ["a"], false);
        assert_eq!(list_width(&app, 200), LIST_MIN);
        let long = "x".repeat(200);
        let app = App::new("build", [long.as_str()], false);
        assert_eq!(list_width(&app, 200), 80);
    }

    #[test]
    fn a_narrow_list_gives_the_output_its_room_and_keeps_the_ends_of_names() {
        use ratatui::{Terminal, backend::TestBackend};
        let steps = ["packages/billing:compile", "packages/billing:lint"];
        let mut app = App::new("build", steps, false);
        let mut terminal = Terminal::new(TestBackend::new(100, 12)).unwrap();
        terminal.draw(|f| render(f, &mut app)).unwrap();
        let before = app.log_area.width;
        app.narrow = true;
        terminal.draw(|f| render(f, &mut app)).unwrap();
        assert!(app.log_area.width > before + 10, "{before}");
        let list = app.list_area;
        let row = |y: u16| -> String {
            (list.x..list.right())
                .map(|x| terminal.backend().buffer()[(x, y)].symbol())
                .collect()
        };
        assert!(row(list.y + 1).contains(":compile"), "{}", row(list.y + 1));
        assert!(row(list.y + 2).contains(":lint"), "{}", row(list.y + 2));
        for (w, h) in [(20, 8), (10, 4)] {
            let mut tiny = Terminal::new(TestBackend::new(w, h)).unwrap();
            tiny.draw(|f| render(f, &mut app)).unwrap();
        }
    }

    #[test]
    fn the_screen_draws_at_any_size() {
        use ratatui::{Terminal, backend::TestBackend};
        let mut app = App::new("build", ["compile", "test"], true);
        app.banner = Some("ciabatta 0.7.6, remote cache 0.7.0".into());
        app.apply_update(crate::runner::ProgressUpdate::StepNeedsChoice {
            workflow: "build".into(),
            step: "test".into(),
            message: "tests failed, and this message is long enough to wrap".into(),
            options: vec!["retry".into(), "skip".into()],
        });
        for (w, h) in [(120, 40), (40, 10), (10, 4)] {
            let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
            terminal.draw(|f| render(f, &mut app)).unwrap();
        }
    }

    /// Clicks are aimed at what is on screen, so the rows are found by reading
    /// the frame, with the list scrolled as well as at its top.
    #[test]
    fn clicking_a_step_selects_the_one_drawn_there() {
        use ratatui::{Terminal, backend::TestBackend};
        let names: Vec<String> = (0..30).map(|i| format!("step-{i:02}")).collect();
        let mut app = App::new("build", names.iter().map(String::as_str), false);
        let mut terminal = Terminal::new(TestBackend::new(80, 14)).unwrap();
        for start in [0, 30] {
            app.selected = start;
            terminal.draw(|f| render(f, &mut app)).unwrap();
            let list = app.list_area;
            let drawn: Vec<(u16, String)> = (list.y..list.bottom())
                .map(|y| {
                    let row: String = (list.x..list.right())
                        .map(|x| terminal.backend().buffer()[(x, y)].symbol())
                        .collect();
                    (y, row)
                })
                .filter(|(_, row)| row.contains("step-"))
                .collect();
            assert!(drawn.len() > 3, "{drawn:?}");
            for (y, row) in drawn {
                assert!(app.click_entry(list.x + 2, y));
                let name = &app.selected_step().unwrap().name;
                assert!(row.contains(name.as_str()), "{name} at {row}");
            }
            // The border above, and the output beside it, aren't the list.
            assert!(!app.click_entry(list.x, list.y - 1));
            assert!(!app.click_entry(list.right() + 1, list.y));
        }

        // Nor is the empty space under a short list.
        let mut app = App::new("build", ["only"], false);
        terminal.draw(|f| render(f, &mut app)).unwrap();
        let list = app.list_area;
        assert!(app.click_entry(list.x, list.y + 1));
        assert!(!app.click_entry(list.x, list.y + 2));
        assert_eq!(app.selected_step().unwrap().name, "only");
    }

    #[test]
    fn the_env_report_keeps_its_colours_without_its_escapes() {
        // A key and a faint note, as the env report writes its rows.
        let line = format!(
            "{}  {}",
            owo_colors::OwoColorize::style(&"GREETING", owo_colors::Style::new().green().bold()),
            owo_colors::OwoColorize::style(&"[env]", owo_colors::Style::new().dimmed()),
        );
        let rows = ansi_rows(&line, 80);
        assert_eq!(rows.len(), 1);
        let text: String = rows[0].spans.iter().map(|s| s.content.as_ref()).collect();
        assert_eq!(text, "GREETING  [env]", "no escape survives");
        let key = &rows[0].spans[0];
        assert_eq!(key.content, "GREETING");
        assert_eq!(key.style.fg, Some(Color::Green));
        assert!(key.style.add_modifier.contains(Modifier::BOLD));
        let note = rows[0].spans.last().unwrap();
        assert_eq!(note.content, "[env]");
        assert_eq!(note.style.fg, Some(Color::DarkGray));
    }

    #[test]
    fn every_way_of_writing_a_colour_is_drawn() {
        let first = |line: &str| ansi_rows(line, 80)[0].spans[0].style;
        assert_eq!(first("\x1b[38;5;208mx").fg, Some(Color::Indexed(208)));
        assert_eq!(first("\x1b[38;2;1;2;3mx").fg, Some(Color::Rgb(1, 2, 3)));
        assert_eq!(first("\x1b[38:2::1:2:3mx").fg, Some(Color::Rgb(1, 2, 3)));
        assert_eq!(first("\x1b[38:2:1:2:3mx").fg, Some(Color::Rgb(1, 2, 3)));
        assert_eq!(first("\x1b[48;5;4;31mx").bg, Some(Color::Indexed(4)));
        assert_eq!(first("\x1b[48;5;4;31mx").fg, Some(Color::Red));
        assert_eq!(first("\x1b[42;30mx").bg, Some(Color::Green));
        assert_eq!(
            first("\x1b[31m\x1b[mx").fg,
            Some(Color::Gray),
            "a bare reset"
        );
        // Counting a line's rows agrees with drawing them, cut off or not.
        for line in [
            "",
            "\x1b[1mab\x1b[0mcde",
            "abc\x1b[3",
            "\x1b[2Kabcdé\x1b[m",
            "a\x1b7bcd",
        ] {
            assert_eq!(rows_in(line, 3), ansi_rows(line, 3).len(), "{line:?}");
        }
        // Ending bold leaves the colour alone.
        let after = first("\x1b[1;32m\x1b[22mx");
        assert_eq!(after.fg, Some(Color::Green));
        assert!(!after.add_modifier.contains(Modifier::BOLD));
    }

    #[test]
    fn a_steps_own_colours_reach_the_screen() {
        use ratatui::{Terminal, backend::TestBackend};
        let mut app = App::new("build", ["compile"], false);
        for line in ["\x1b[2K\x1b[35mpurple\x1b[0m plain", "error: uncoloured"] {
            app.apply_update(crate::runner::ProgressUpdate::StepLog {
                workflow: "build".into(),
                step: "compile".into(),
                line: line.into(),
            });
        }
        app.select_last();
        let mut terminal = Terminal::new(TestBackend::new(80, 10)).unwrap();
        terminal.draw(|f| render(f, &mut app)).unwrap();
        let at = app.log_area;
        let cell = |x: u16, y: u16| terminal.backend().buffer()[(at.x + x, at.y + y)].clone();
        assert_eq!((cell(0, 0).symbol(), cell(0, 0).fg), ("p", Color::Magenta));
        assert_eq!((cell(7, 0).symbol(), cell(7, 0).fg), ("p", Color::Gray));
        assert_eq!(cell(0, 1).fg, Color::Red, "still marked by what it says");
    }

    /// Only the rows on screen are built, so they have to be the right ones.
    #[test]
    fn scrolling_lands_on_the_same_rows_as_drawing_them_all() {
        use ratatui::{Terminal, backend::TestBackend};
        let mut app = App::new("build", ["compile"], false);
        app.run.logs = (0..40)
            .map(|i| match i % 3 {
                0 => format!("\x1b[32m{}\x1b[0m", format!("{i:02}").repeat(60)),
                1 => String::new(),
                _ => format!("{i:02}").repeat(i),
            })
            .collect();
        let mut terminal = Terminal::new(TestBackend::new(70, 14)).unwrap();
        for back in [None, Some(1), Some(7), Some(30), Some(5000)] {
            app.scroll = back;
            app.seen_rows = None;
            terminal.draw(|f| render(f, &mut app)).unwrap();
            let at = app.log_area;
            let all: Vec<String> = app
                .run
                .logs
                .iter()
                .flat_map(|l| log_rows(l, at.width as usize))
                .map(|row| row.to_string())
                .collect();
            let most = all.len() - at.height as usize;
            let start = most - back.unwrap_or(0).min(most);
            for y in 0..at.height {
                let drawn: String = (at.x..at.right())
                    .map(|x| terminal.backend().buffer()[(x, at.y + y)].symbol())
                    .collect();
                assert_eq!(
                    drawn.trim_end(),
                    all[start + y as usize],
                    "{back:?} row {y}"
                );
            }
        }
    }

    #[test]
    fn coloured_lines_wrap_by_what_is_visible() {
        let line = format!("\x1b[31m{}\x1b[0m", "x".repeat(25));
        let rows = ansi_rows(&line, 10);
        assert_eq!(rows.len(), 3, "25 visible characters, 10 to a row");
        assert!(rows.iter().all(|r| r.spans[0].style.fg == Some(Color::Red)));
        assert_eq!(ansi_rows("", 10).len(), 1, "a blank line stays a row");
    }

    #[test]
    fn selecting_draws_the_text_alone() {
        use ratatui::{Terminal, backend::TestBackend};
        let mut app = App::new("build", ["compile"], false);
        app.run.logs.push("copy me".into());
        app.selecting = true;
        let mut terminal = Terminal::new(TestBackend::new(60, 8)).unwrap();
        terminal.draw(|f| render(f, &mut app)).unwrap();
        let screen: Vec<String> = (0..8)
            .map(|y| {
                (0..60)
                    .map(|x| terminal.backend().buffer()[(x, y)].symbol())
                    .collect()
            })
            .collect();
        // The line starts the row, with no border or step list beside it.
        assert!(
            screen.iter().any(|row| row.trim_end() == "copy me"),
            "{screen:#?}"
        );
        assert!(!screen.concat().contains('│'), "{screen:#?}");
    }
}
