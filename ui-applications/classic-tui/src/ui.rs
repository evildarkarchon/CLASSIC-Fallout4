use ratatui::Frame;
use ratatui::layout::{Alignment, Constraint, Layout, Position, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span, Text};
use ratatui::widgets::{Block, BorderType, Borders, Gauge, Paragraph, Tabs, Wrap};

use crate::PresentedLine;
use crate::app::{App, ClickAreas, Overlay, PapyrusMonitorStatus, TabIndex};
use crate::tabs::articles_tab::{ArticlesTabRenderData, render_articles_tab};
use crate::tabs::backup_tab::{BackupTabRenderData, render_backup_tab};
use crate::tabs::main_tab::{MainFocus, MainTabRenderData, render_main_tab};
use crate::tabs::results_tab::{ResultsTabRenderData, render_results_tab};
use crate::theme;

/// Styles core-rendered display lines by severity, one colour per whole line.
///
/// Severity is the only thing core says about how a line should read, and colour is this
/// frontend's answer to it — a CLI answering "plain text" to every severity would be equally
/// correct. Nothing about the words changes either way, which is the point: a failure stands out
/// without being reworded.
fn severity_styled(lines: &[PresentedLine]) -> Text<'static> {
    Text::from(
        lines
            .iter()
            .map(|line| {
                Line::from(line.text.clone())
                    .style(Style::default().fg(theme::severity_color(line.severity)))
            })
            .collect::<Vec<_>>(),
    )
}

impl App {
    pub fn render(&mut self, frame: &mut Frame<'_>) {
        let area = frame.area();

        if area.width < 80 || area.height < 24 {
            let warning = Paragraph::new("Terminal too small. Minimum: 80x24")
                .alignment(Alignment::Center)
                .style(Style::default().fg(theme::ERROR));
            frame.render_widget(warning, area);
            return;
        }

        let [title_area, tabs_area, content_area, status_area] = Layout::vertical([
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Min(10),
            Constraint::Length(1),
        ])
        .areas(area);

        self.render_title(frame, title_area);
        self.render_tabs(frame, tabs_area);

        let mut click_areas = ClickAreas {
            tab_areas: tab_areas(tabs_area),
            ..ClickAreas::default()
        };

        match self.active_tab {
            TabIndex::MainOptions => {
                let data = MainTabRenderData {
                    staging_mods: &self.staging_mods_input.value,
                    custom_scan: &self.custom_scan_input.value,
                    focus: self.main_focus,
                    scan_in_progress: self.scan_in_progress,
                    update_checking: self.update_checking,
                    papyrus_active: self.is_papyrus_monitor_active(),
                    staging_validation: self.staging_validation_state(),
                    custom_validation: self.custom_validation_state(),
                };
                click_areas.main = render_main_tab(frame, content_area, &data);
            }
            TabIndex::FileBackup => {
                let data = BackupTabRenderData {
                    selected_row: self.backup_selected_row,
                    exists: self.backup_exists,
                };
                click_areas.backup = render_backup_tab(frame, content_area, &data);
            }
            TabIndex::Articles => {
                let data = ArticlesTabRenderData {
                    selected: self.articles_selected,
                };
                click_areas.articles = render_articles_tab(frame, content_area, &data);
            }
            TabIndex::Results => {
                let data = ResultsTabRenderData {
                    reports: self.results.catalog.entries(),
                    filtered_indices: &self.results.filtered_indices,
                    selected_filtered: self.results.selected_filtered,
                    search_query: &self.results.search_query,
                    sort_ascending: self.results.sort_ascending,
                    focus: self.results.focus,
                    rendered_lines: &self.results.rendered_lines,
                    rendered_links: &self.results.rendered_links,
                    active_link_index: self.results.active_link_index,
                    scroll_offset: self.results.scroll_offset,
                    list_panel_width: self.results.list_panel_width,
                };
                click_areas.results = render_results_tab(frame, content_area, &data);
                self.results_set_viewport_height(click_areas.results.viewer_viewport_height);
            }
        }

        self.click_areas = click_areas;
        self.render_status(frame, status_area);
        self.render_overlay(frame, area);
        self.render_cursor(frame);
    }

    fn render_title(&self, frame: &mut Frame<'_>, area: Rect) {
        let title = "CLASSIC v9.0.0";
        let hints = "F1:Help  Ctrl+O:Settings  Q:Quit";
        let mut line = format!(" {title}");
        if area.width as usize > line.len() + hints.len() {
            let gap = area.width as usize - line.len() - hints.len();
            line.push_str(&" ".repeat(gap));
            line.push_str(hints);
        }
        frame.render_widget(
            Paragraph::new(line).style(Style::default().fg(theme::TEXT_PRIMARY)),
            area,
        );
    }

    fn render_tabs(&self, frame: &mut Frame<'_>, area: Rect) {
        let tabs = Tabs::new(TabIndex::NAMES)
            .select(self.active_tab as usize)
            .highlight_style(
                Style::default()
                    .fg(theme::ACCENT_BLUE)
                    .add_modifier(Modifier::BOLD),
            )
            .divider(" │ ");
        frame.render_widget(tabs, area);
    }

    fn render_status(&self, frame: &mut Frame<'_>, area: Rect) {
        let [status_text_area, progress_area] =
            Layout::horizontal([Constraint::Min(10), Constraint::Length(24)]).areas(area);

        let status_text = if self.scan_progress < 0.0 {
            let spinner = ["-", "\\", "|", "/"];
            let index = self.tick_count % spinner.len();
            format!("{} {}", spinner[index], self.scan_status)
        } else {
            self.scan_status.clone()
        };

        // A Crash Log Scan Run colours this row by the severity core gave its line; anything else
        // that wrote here — a backup outcome, a clipboard result — has no severity and stays
        // neutral. That is what lets a failed run stand out without its wording changing.
        let status_colour = self
            .scan_status_severity()
            .map_or(theme::TEXT_PRIMARY, theme::severity_color);
        frame.render_widget(
            Paragraph::new(status_text).style(Style::default().fg(status_colour)),
            status_text_area,
        );

        let percent = if self.scan_progress < 0.0 {
            0.0
        } else {
            self.scan_progress.clamp(0.0, 100.0)
        };

        let gauge = Gauge::default()
            .gauge_style(Style::default().fg(theme::ACCENT_BLUE))
            .percent(percent as u16)
            .label(format!("{percent:.0}%"));
        frame.render_widget(gauge, progress_area);
    }

    fn render_overlay(&self, frame: &mut Frame<'_>, area: Rect) {
        let Some(overlay) = self.active_overlay.as_ref() else {
            return;
        };

        let (maximum_width, maximum_height) = match overlay {
            Overlay::Help
            | Overlay::ScanSummary
            | Overlay::LocalIgnoreRecovery
            | Overlay::GameSetupReport => (88, 22),
            Overlay::PapyrusMonitor => (96, 16),
            _ => (68, 11),
        };
        let width = area.width.min(maximum_width);
        let height = area.height.min(maximum_height);
        let x = area.x + (area.width.saturating_sub(width)) / 2;
        let y = area.y + (area.height.saturating_sub(height)) / 2;
        let overlay_area = Rect::new(x, y, width, height);

        let (title, body): (&str, Text<'static>) = match overlay {
            Overlay::About => (
                "About",
                "CLASSIC\nCrash Log Auto Scanner & Setup Integrity Checker\n\nVersion 9.0.0\n\nPress Esc to close"
                    .into(),
            ),
            Overlay::Help => ("Help", self.help_overlay_text().into()),
            Overlay::Settings => (
                "Settings",
                self.settings_overlay_text().into(),
            ),
            // The two scan-run overlays are the only ones carrying core severities, so they are the
            // only ones styled per line. Everything else here is this frontend's own text with no
            // severity to honour.
            Overlay::ScanSummary => (
                "Last Crash Log Scan Run",
                severity_styled(&self.scan_run_summary_lines()),
            ),
            Overlay::LocalIgnoreRecovery => (
                "Local Ignore Recovery Required",
                severity_styled(&self.local_ignore_recovery_lines()),
            ),
            Overlay::PapyrusMonitor => ("Papyrus Monitor", self.papyrus_monitor_overlay_text()),
            Overlay::GameSetupReport => (
                "Game Setup Report",
                self.game_setup_report_overlay_text(),
            ),
            Overlay::ConfirmRemoveBackup(backup_type) => {
                let text = format!(
                    "Remove {} backup?\n\nThis will delete all backed up files permanently.\n\nPress Enter to confirm, Esc to cancel",
                    backup_type.display_name()
                );
                ("Confirm Remove", text.into())
            }
            Overlay::ConfirmDeleteReport(filename) => {
                let text = format!(
                    "Delete {filename}?\n\nThis report will be permanently removed.\n\nPress Enter to confirm, Esc to cancel"
                );
                ("Confirm Delete", text.into())
            }
        };

        let block = Block::default()
            .title(Line::from(title).style(Style::default().add_modifier(Modifier::BOLD)))
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(theme::BORDER_FOCUS))
            .style(Style::default().bg(theme::BG_SURFACE));

        let paragraph = Paragraph::new(body)
            .style(Style::default().fg(theme::TEXT_PRIMARY))
            .block(block)
            .alignment(Alignment::Left)
            .wrap(Wrap { trim: false });
        let paragraph = match overlay {
            Overlay::Help => paragraph.scroll((self.help_scroll, 0)),
            Overlay::ScanSummary => paragraph.scroll((self.scan_summary_scroll, 0)),
            Overlay::GameSetupReport => paragraph.scroll((self.game_setup_report_scroll, 0)),
            Overlay::LocalIgnoreRecovery => {
                paragraph.scroll((self.local_ignore_recovery_scroll, 0))
            }
            _ => paragraph,
        };

        frame.render_widget(paragraph, overlay_area);
    }

    fn game_setup_report_overlay_text(&self) -> Text<'static> {
        match &self.game_setup_report_overlay {
            Some(display) => {
                let mut lines = Vec::new();
                lines.push(
                    Line::from(display.headline.clone()).style(
                        Style::default()
                            .fg(theme::game_setup_severity_color(display.severity))
                            .add_modifier(Modifier::BOLD),
                    ),
                );
                for detail in &display.detail_lines {
                    lines.push(Line::from(detail.clone()));
                }
                lines.push(Line::from(""));
                let body = display.report_body.trim_end();
                if body.is_empty() {
                    lines.push(Line::from("No report content available."));
                } else {
                    for body_line in body.lines() {
                        lines.push(Line::from(body_line.to_string()));
                    }
                }
                lines.push(Line::from(""));
                lines.push(
                    Line::from("Up/Down/PgUp/PgDn: Scroll  •  Esc/Enter: Close")
                        .style(Style::default().fg(theme::TEXT_MUTED)),
                );
                Text::from(lines)
            }
            None => Text::from("No Game Setup Report available.\n\nPress Esc to close"),
        }
    }

    fn papyrus_monitor_overlay_text(&self) -> Text<'static> {
        let (status_line, status_color, waiting_hint) = match self.papyrus_monitor_status() {
            PapyrusMonitorStatus::NotConfigured => {
                return Text::from(vec![
                    Line::from("Papyrus Monitor is not configured").style(
                        Style::default()
                            .fg(theme::WARNING)
                            .add_modifier(Modifier::BOLD),
                    ),
                    Line::from(""),
                    Line::from(
                        "Configure Documents Folder or Papyrus Log Path in User Settings \
                         (CLASSIC Settings.yaml) to monitor Papyrus.0.log.",
                    ),
                    Line::from(""),
                    Line::from("Press Esc or F7 to close.")
                        .style(Style::default().fg(theme::TEXT_MUTED)),
                ]);
            }
            PapyrusMonitorStatus::Waiting => (
                "Status: Waiting — Waiting for Papyrus.0.log...".to_string(),
                theme::WARNING,
                Some("Ensure Papyrus logging is enabled and launch the game."),
            ),
            PapyrusMonitorStatus::Monitoring => (
                "Status: Monitoring — Live updates active".to_string(),
                theme::SUCCESS_TEXT,
                None,
            ),
            PapyrusMonitorStatus::Rotated => (
                "Status: Rotated — Log rotated, counters reset".to_string(),
                theme::WARNING,
                None,
            ),
            PapyrusMonitorStatus::Error(message) => {
                (format!("Status: Error — {message}"), theme::ERROR, None)
            }
            PapyrusMonitorStatus::Idle => ("Status: Stopped".to_string(), theme::TEXT_MUTED, None),
        };

        let path_display = self
            .papyrus_monitor_path()
            .map(|path| path.display().to_string())
            .unwrap_or_else(|| "(none)".to_string());

        let stats = self.papyrus_monitor_stats();
        let dumps_color = if stats.dumps > 0 {
            theme::NOTICE
        } else {
            theme::TEXT_PRIMARY
        };
        let stacks_color = if stats.stacks > 0 {
            theme::NOTICE
        } else {
            theme::TEXT_PRIMARY
        };
        let warnings_color = if stats.warnings > 0 {
            theme::WARNING
        } else {
            theme::TEXT_PRIMARY
        };
        let errors_color = if stats.errors > 0 {
            theme::ERROR
        } else {
            theme::TEXT_PRIMARY
        };

        let mut lines = vec![
            Line::from(status_line).style(
                Style::default()
                    .fg(status_color)
                    .add_modifier(Modifier::BOLD),
            ),
            Line::from(vec![
                Span::styled("Path: ", Style::default().fg(theme::TEXT_MUTED)),
                Span::styled(path_display, Style::default().fg(theme::TEXT_PRIMARY)),
            ]),
            Line::from(""),
            Line::from(vec![
                Span::styled("Dumps:           ", Style::default().fg(theme::TEXT_MUTED)),
                Span::styled(
                    format!("{:<12}", stats.dumps),
                    Style::default()
                        .fg(dumps_color)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled("Warnings:        ", Style::default().fg(theme::TEXT_MUTED)),
                Span::styled(
                    stats.warnings.to_string(),
                    Style::default()
                        .fg(warnings_color)
                        .add_modifier(Modifier::BOLD),
                ),
            ]),
            Line::from(vec![
                Span::styled("Stacks:          ", Style::default().fg(theme::TEXT_MUTED)),
                Span::styled(
                    format!("{:<12}", stats.stacks),
                    Style::default()
                        .fg(stacks_color)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled("Errors:          ", Style::default().fg(theme::TEXT_MUTED)),
                Span::styled(
                    stats.errors.to_string(),
                    Style::default()
                        .fg(errors_color)
                        .add_modifier(Modifier::BOLD),
                ),
            ]),
            Line::from(vec![
                Span::styled("Lines Processed: ", Style::default().fg(theme::TEXT_MUTED)),
                Span::styled(
                    format!("{:<12}", stats.lines_processed),
                    Style::default()
                        .fg(theme::TEXT_PRIMARY)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled("Dumps/Stacks:    ", Style::default().fg(theme::TEXT_MUTED)),
                Span::styled(
                    format!("{:.2}", stats.dumps_to_stacks_ratio()),
                    Style::default()
                        .fg(theme::TEXT_PRIMARY)
                        .add_modifier(Modifier::BOLD),
                ),
            ]),
            Line::from(""),
        ];

        if let Some(hint) = waiting_hint {
            lines.push(Line::from(hint).style(Style::default().fg(theme::TEXT_MUTED)));
        }

        lines.push(
            Line::from("Press Esc or F7 to close and stop monitoring.")
                .style(Style::default().fg(theme::TEXT_MUTED)),
        );

        Text::from(lines)
    }

    fn render_cursor(&self, frame: &mut Frame<'_>) {
        let area = match self.main_focus {
            MainFocus::StagingInput => self.click_areas.main.staging_input,
            MainFocus::CustomInput => self.click_areas.main.custom_input,
            _ => return,
        };

        if self.active_tab != TabIndex::MainOptions || self.active_overlay.is_some() {
            return;
        }

        let input = match self.main_focus {
            MainFocus::StagingInput => &self.staging_mods_input,
            MainFocus::CustomInput => &self.custom_scan_input,
            _ => return,
        };

        let x = area.x.saturating_add(1 + input.cursor as u16);
        let max_x = area.x.saturating_add(area.width.saturating_sub(2));
        let cursor_x = x.min(max_x);
        let cursor_y = area.y.saturating_add(1);

        frame.set_cursor_position(Position::new(cursor_x, cursor_y));
    }
}

fn tab_areas(area: Rect) -> Vec<(TabIndex, Rect)> {
    let mut areas = Vec::new();
    let mut x = area.x;

    for (index, name) in TabIndex::NAMES.iter().enumerate() {
        let width = name.len() as u16 + 2;
        let rect = Rect::new(x, area.y, width, area.height);
        areas.push((TabIndex::from_index(index), rect));
        x = x.saturating_add(width + 3);
    }

    areas
}
