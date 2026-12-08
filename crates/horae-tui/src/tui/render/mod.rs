//! TUI 渲染，按渲染职责拆分：
//! - [`banners`] — 顶部横幅（周回顾进度 / 番茄成就）与状态栏。
//! - [`input`] — 输入/编辑弹层、快速录入实时解析预览与 Tab 补全下拉。
//! - [`popups`] — 确认弹层、今日任务/到期提醒弹窗与专注模式进度环。
//! - [`help`] — 语法说明面板与左侧引导栏内容。
//! - [`detail`] — 右侧任务详情面板内容。
//!
//! `AppRender` trait 与其实现（视图分发、三栏布局、列表/工作流/详情/抽屉）
//! 是一个整体，留在本文件；各子模块通过 `pub(super)` 方法供其调用。

use super::app::{App, Mode, Pane, View};
use super::icons::Icon;
use super::keys::{ctx_of, help_rows, KeyGroup};
use super::ui::build_list_items;
use ratatui::symbols::border;
use ratatui::{
    layout::{Alignment, Constraint, Direction, Layout, Rect},
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, List, Paragraph},
    Frame,
};
use unicode_width::UnicodeWidthStr;

pub(crate) trait AppRender {
    fn render(&mut self, f: &mut Frame);
    fn render_lock_screen(&mut self, f: &mut Frame, size: Rect);
    fn render_focus_mode(&mut self, f: &mut Frame, area: Rect);
    fn render_help_drawer(&self, f: &mut Frame, area: Rect);
    fn render_syntax_drawer(&self, f: &mut Frame, area: Rect);
    fn centered_rect(&self, percent_x: u16, percent_y: u16, r: Rect) -> Rect;
    fn render_guide(&self, f: &mut Frame, area: Rect);
    fn render_list(&mut self, f: &mut Frame, area: Rect);
    fn render_workflow(&self, f: &mut Frame, area: Rect);
    fn render_todoist_sync_action(&self, f: &mut Frame, area: Rect);
    fn render_todoist_sync_status(&self, f: &mut Frame, area: Rect);
    fn workflow_lines(&self) -> Vec<Line<'static>>;
    fn render_workflow_side(&self, f: &mut Frame, area: Rect);
    fn workflow_side_lines(&self) -> Vec<Line<'static>>;
    fn render_detail(&mut self, f: &mut Frame, area: Rect);
}

impl<'a> AppRender for App<'a> {
    fn render(&mut self, f: &mut ratatui::Frame) {
        let size = f.area();

        // ── 密码锁定模式：全屏接管，保护数据安全 ──
        if self.locked {
            self.render_lock_screen(f, size);
            return;
        }

        // ── 番茄专注模式：全屏接管 ──
        {
            let is_active = self.pomo.phase != horae_core::model::pomodoro::Phase::Idle;
            if is_active {
                self.hide_pomo_banner = false; // reset so it shows up next time it becomes Idle
                self.render_focus_mode(f, size);
                return;
            }
        }

        // ── 快速录入纯净专注模式：全屏接管，消除多栏与横幅等背景干扰 ──
        if self.is_zen_capturing() {
            f.render_widget(ratatui::widgets::Clear, size);
            let bg_block = Block::default().style(Style::default().bg(self.theme.bg));
            f.render_widget(bg_block, size);

            // 屏幕最底部单行 Zen 快捷键指示
            let hint_line = Line::from(vec![
                Span::styled(
                    " [Enter] ",
                    Style::default()
                        .fg(self.theme.accent)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    tr!(self.lang, "保存入库", "save"),
                    Style::default().fg(self.theme.text_dim),
                ),
                Span::styled(
                    "  •  [Tab] ",
                    Style::default()
                        .fg(self.theme.accent)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    tr!(self.lang, "智能补全", "complete"),
                    Style::default().fg(self.theme.text_dim),
                ),
                Span::styled(
                    "  •  [Ctrl+P] ",
                    Style::default()
                        .fg(self.theme.accent)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    if self.show_syntax {
                        tr!(self.lang, "收起语法", "hide syntax")
                    } else {
                        tr!(self.lang, "语法速查", "syntax")
                    },
                    Style::default().fg(self.theme.text_dim),
                ),
                Span::styled(
                    "  •  [Esc] ",
                    Style::default()
                        .fg(self.theme.accent)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    tr!(self.lang, "退出", "exit"),
                    Style::default().fg(self.theme.text_dim),
                ),
            ]);
            let hint_area = Rect {
                x: 0,
                y: size.height.saturating_sub(1),
                width: size.width,
                height: 1,
            };
            f.render_widget(
                Paragraph::new(hint_line).alignment(Alignment::Center),
                hint_area,
            );

            if self.show_syntax {
                let (_, syntax_area_opt) = self.capture_layout_geometry(size);
                if let Some(syntax_area) = syntax_area_opt {
                    self.render_syntax_drawer(f, syntax_area);
                }
            }

            self.render_input_overlay(f, size);

            if self.popup.is_some() {
                self.render_popups(f, size);
            }
            return;
        }

        let main_area = self.render_banners(f, size);

        self.list_state.select(Some(self.selected));
        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Min(0), Constraint::Length(1)])
            .split(main_area);

        // 三栏自适应布局：兼顾左侧导航栏的视觉协调（保持约 21% 的自然比重），同时给任务详情栏释放适当空间
        let w = chunks[0].width;
        let (left_pct, center_pct, right_pct) = if w < 90 {
            (22, 42, 36)
        } else if w <= 110 {
            (21, 44, 35)
        } else {
            (21, 42, 37)
        };

        let body = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([
                Constraint::Percentage(left_pct),
                Constraint::Percentage(center_pct),
                Constraint::Percentage(right_pct),
            ])
            .split(chunks[0]);

        self.render_guide(f, body[0]);
        self.render_list(f, body[1]);
        self.render_detail(f, body[2]);

        self.render_status_bar(f, chunks[1]);

        if self.show_syntax {
            let syntax_area = if self.mode.is_input() {
                let (_, syntax_area_opt) = self.capture_layout_geometry(size);
                syntax_area_opt.unwrap_or_else(|| self.centered_rect(76, 30, size))
            } else {
                self.centered_rect(76, 30, size)
            };
            self.render_syntax_drawer(f, syntax_area);
        }

        match self.mode {
            Mode::ConfirmArchive | Mode::ConfirmPurge | Mode::ConfirmProfileDelete => {
                self.render_confirm_overlay(f, size);
            }
            Mode::Normal | Mode::Visual | Mode::ChecklistFocus => {}
            _ => self.render_input_overlay(f, size),
        }

        if self.show_help {
            let help_area = self.centered_rect(72, size.height.saturating_sub(4), size);
            self.render_help_drawer(f, help_area);
        }

        if self.popup.is_some() {
            self.render_popups(f, size);
        }
    }

    fn render_focus_mode(&mut self, f: &mut Frame, area: Rect) {
        self.render_focus_view(f, area);
    }

    fn render_lock_screen(&mut self, f: &mut Frame, size: Rect) {
        f.render_widget(ratatui::widgets::Clear, size);
        let bg_block = Block::default().style(Style::default().bg(self.theme.bg));
        f.render_widget(bg_block, size);

        let area = self.centered_rect(54, 13, size);
        f.render_widget(ratatui::widgets::Clear, area);

        let block = Block::default()
            .borders(Borders::ALL)
            .border_set(border::ROUNDED)
            .border_style(Style::default().fg(self.theme.accent))
            .padding(ratatui::widgets::Padding::horizontal(2))
            .title(tr!(
                self.lang,
                " 🔒 密码保护模式 · 已锁定 ",
                " 🔒 Password Protection · Locked "
            ));

        let masked_input: String = "● ".repeat(self.lock_input.chars().count());
        let is_empty = masked_input.is_empty();
        let mut lines = vec![
            Line::from(""),
            Line::from(vec![Span::styled(
                tr!(
                    self.lang,
                    "请输入密码以解锁 horae：",
                    "Please enter password to unlock horae:"
                ),
                Style::default()
                    .fg(self.theme.fg)
                    .add_modifier(Modifier::BOLD),
            )]),
            Line::from(""),
            Line::from(vec![
                Span::styled(" [ ", Style::default().fg(self.theme.accent)),
                Span::styled(
                    if is_empty {
                        tr!(self.lang, "输入密码...", "enter password...").to_string()
                    } else {
                        masked_input
                    },
                    if is_empty {
                        Style::default().fg(self.theme.text_dim)
                    } else {
                        Style::default()
                            .fg(self.theme.fg)
                            .add_modifier(Modifier::BOLD)
                    },
                ),
                Span::styled(" ]", Style::default().fg(self.theme.accent)),
            ]),
            Line::from(""),
        ];

        if let Some(ref err) = self.lock_error {
            lines.push(Line::from(vec![Span::styled(
                format!(" ✗ {}", err),
                Style::default().fg(self.theme.text_urgent),
            )]));
        } else {
            lines.push(Line::from(""));
        }

        lines.push(Line::from(vec![
            Span::styled(
                " [Enter] ",
                Style::default()
                    .fg(self.theme.accent)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                tr!(self.lang, "解锁", "Unlock"),
                Style::default().fg(self.theme.text_dim),
            ),
            Span::styled(
                "  •  [Esc] ",
                Style::default()
                    .fg(self.theme.accent)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                tr!(self.lang, "退出", "Exit"),
                Style::default().fg(self.theme.text_dim),
            ),
            Span::styled(
                "  •  [Ctrl+U] ",
                Style::default()
                    .fg(self.theme.accent)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                tr!(self.lang, "清空", "Clear"),
                Style::default().fg(self.theme.text_dim),
            ),
        ]));

        let p = Paragraph::new(lines)
            .block(block)
            .alignment(Alignment::Center);
        f.render_widget(p, area);
    }

    fn render_help_drawer(&self, f: &mut ratatui::Frame, area: ratatui::layout::Rect) {
        f.render_widget(ratatui::widgets::Clear, area);
        let keys_block = Block::default()
            .borders(Borders::ALL)
            .border_set(border::ROUNDED)
            .padding(ratatui::widgets::Padding::horizontal(1))
            .border_style(Style::default().fg(self.theme.accent))
            .title(tr!(
                self.lang,
                " 快捷键指南 (F1/?) · hjkl 滚动 · Esc 关闭 ",
                " Shortcuts (F1/?) · hjkl scroll · Esc close "
            ));

        let ctx = ctx_of(self);
        let rows = help_rows(&ctx, self.lang);
        let mut lines: Vec<Line> = Vec::new();
        let mut last_group: Option<KeyGroup> = None;
        for (g, k, desc, applicable) in rows {
            if last_group != Some(g) {
                lines.push(Line::from(Span::styled(
                    g.title(self.lang),
                    Style::default()
                        .fg(self.theme.text_dim)
                        .add_modifier(Modifier::BOLD),
                )));
                last_group = Some(g);
            }
            if applicable {
                lines.push(Line::from(vec![
                    Span::styled(
                        format!("{:>6} ", k),
                        Style::default()
                            .fg(self.theme.accent)
                            .add_modifier(Modifier::BOLD),
                    ),
                    Span::raw(desc),
                ]));
            } else {
                lines.push(Line::from(vec![
                    Span::styled(
                        format!("{:>6} ", k),
                        Style::default().fg(self.theme.text_dim),
                    ),
                    Span::styled(desc, Style::default().fg(self.theme.text_dim)),
                ]));
            }
        }

        let content_h = area.height.saturating_sub(2) as usize;
        let scroll = self.help_scroll.min(lines.len().saturating_sub(content_h));
        f.render_widget(
            Paragraph::new(lines)
                .scroll((scroll as u16, 0))
                .block(keys_block),
            area,
        );
    }

    fn render_syntax_drawer(&self, f: &mut ratatui::Frame, area: ratatui::layout::Rect) {
        f.render_widget(ratatui::widgets::Clear, area);
        let scroll_hint = if self.syntax_scroll > 0 {
            tr!(self.lang, " · PgUp/PgDn 翻卷", " · PgUp/PgDn")
        } else {
            ""
        };
        let title_str = format!(
            "{}{}",
            tr!(
                self.lang,
                " 语法说明指南 (Ctrl+P 收起) ",
                " Syntax guide (Ctrl+P to close) "
            ),
            scroll_hint
        );
        let syntax_block = Block::default()
            .borders(Borders::ALL)
            .border_set(border::ROUNDED)
            .padding(ratatui::widgets::Padding::horizontal(1))
            .border_style(Style::default().fg(self.theme.accent))
            .title(title_str);
        let syntax = self.syntax_lines();
        let para = Paragraph::new(syntax)
            .block(syntax_block)
            .scroll((self.syntax_scroll as u16, 0))
            .wrap(ratatui::widgets::Wrap { trim: false });
        f.render_widget(para, area);
    }

    fn centered_rect(&self, percent_x: u16, height: u16, r: Rect) -> Rect {
        let popup_layout = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(r.height.saturating_sub(height) / 2),
                Constraint::Length(height),
                Constraint::Min(0),
            ])
            .split(r);

        Layout::default()
            .direction(Direction::Horizontal)
            .constraints([
                Constraint::Percentage((100 - percent_x) / 2),
                Constraint::Percentage(percent_x),
                Constraint::Percentage((100 - percent_x) / 2),
            ])
            .split(popup_layout[1])[1]
    }

    fn render_guide(&self, f: &mut ratatui::Frame, area: Rect) {
        let lines = self.guide_lines(area);
        let border_color = if self.pane == Pane::Left {
            self.theme.accent
        } else {
            self.theme.text_dim
        };
        f.render_widget(
            Paragraph::new(lines).block(
                Block::default()
                    .borders(Borders::ALL)
                    .border_set(border::ROUNDED)
                    .padding(ratatui::widgets::Padding::horizontal(1))
                    .border_style(Style::default().fg(border_color))
                    .title(tr!(self.lang, " 引导 ", " Guide ")),
            ),
            area,
        );
    }

    fn render_list(&mut self, f: &mut ratatui::Frame, area: Rect) {
        if self.sidebar_sync_selected {
            self.render_todoist_sync_action(f, area);
            return;
        }
        if self.view == View::Workflow {
            self.render_workflow(f, area);
            return;
        }
        let border_color = if self.pane == Pane::Center {
            self.theme.accent
        } else {
            self.theme.text_dim
        };
        let items = build_list_items(self);
        let lunar_suffix = if self.view == View::Today && self.lunar_enabled {
            if let Some(ref cal) = self.calendar_info {
                format!(" [{}]", cal.status_line())
            } else {
                String::new()
            }
        } else {
            String::new()
        };
        let mut filter_suffix = String::new();
        if let Some(ref tf) = self.tag_filter {
            filter_suffix.push_str(&format!(" [@{}]", tf));
        }
        if !self.search_query.is_empty() {
            filter_suffix.push_str(&format!(" [/{}]", self.search_query));
        }
        let title = tr!(
            self.lang,
            " 任务 · {}{}{} ",
            " Tasks · {}{}{} ",
            super::view_label(self.lang, self.view),
            lunar_suffix,
            filter_suffix
        );
        let list = List::new(items)
            .block(
                Block::default()
                    .borders(Borders::ALL)
                    .border_set(border::ROUNDED)
                    .padding(ratatui::widgets::Padding::horizontal(1))
                    .border_style(Style::default().fg(border_color))
                    .title(title),
            )
            .highlight_style(if self.theme.is_dark {
                // 暗色主题：活动行深蓝背景（与标签亮蓝区分），不覆盖任务文本原色。
                if self.pane == Pane::Center {
                    Style::default().bg(self.theme.row_active_bg)
                } else {
                    Style::default().bg(self.theme.hl_bg)
                }
            } else if self.pane == Pane::Center {
                Style::default()
                    .bg(self.theme.hl_bg)
                    .fg(self.theme.hl_fg)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().bg(self.theme.hl_bg)
            });
        f.render_stateful_widget(list, area, &mut self.list_state);

        if self.items.is_empty() && area.height >= 4 && area.width >= 8 {
            let empty_hint = if self.tag_filter.is_some() || !self.search_query.is_empty() {
                tr!(
                    self.lang,
                    "没有匹配过滤条件的任务 · 按 Esc 清除过滤",
                    "No tasks match filter · Press Esc to clear"
                )
            } else {
                match self.view {
                    View::Inbox => tr!(
                        self.lang,
                        "收件箱为空 · 按 a 捕获新想法",
                        "Inbox is empty · Press a to capture"
                    ),
                    View::Archived => tr!(self.lang, "归档箱为空", "Archive is empty"),
                    View::Quotes => tr!(
                        self.lang,
                        "暂无金句 · 录入时加 @quote 或在任务上按 \"",
                        "No quotes yet · Add @quote or press \" on a task"
                    ),
                    _ => tr!(self.lang, "此处暂无任务", "No tasks here"),
                }
            };
            let hint_rect = Rect {
                x: area.x + 2,
                y: area.y + area.height / 2,
                width: area.width.saturating_sub(4),
                height: 1,
            };
            f.render_widget(
                Paragraph::new(Line::from(Span::styled(
                    empty_hint,
                    Style::default().fg(self.theme.text_dim),
                )))
                .alignment(Alignment::Center),
                hint_rect,
            );
        }
    }

    /// GTD 工作流与决策树视图（中心面板）。
    fn render_workflow(&self, f: &mut ratatui::Frame, area: Rect) {
        let border_color = if self.pane == Pane::Center {
            self.theme.accent
        } else {
            self.theme.text_dim
        };
        let title = tr!(
            self.lang,
            " GTD 工作流 · 决策树与五步闭环 ",
            " GTD Workflow · Decision Tree & 5 Steps "
        );
        let lines = self.workflow_lines();
        let content_h = area.height.saturating_sub(2) as usize;
        let top_pad = if content_h > lines.len() {
            ((content_h - lines.len()) / 3).min(3) as u16
        } else {
            0
        };
        let block = Block::default()
            .borders(Borders::ALL)
            .border_set(border::ROUNDED)
            .padding(ratatui::widgets::Padding::new(1, 1, top_pad, 0))
            .border_style(Style::default().fg(border_color))
            .title(title);
        let usable_h = content_h.saturating_sub(top_pad as usize);
        let scroll = self
            .workflow_scroll
            .min(lines.len().saturating_sub(usable_h));
        f.render_widget(
            Paragraph::new(lines)
                .block(block)
                .wrap(ratatui::widgets::Wrap { trim: false })
                .scroll((scroll as u16, 0)),
            area,
        );
    }

    /// Center pane follows the selected virtual sidebar action so focus is visible
    /// across the whole three-pane layout.
    fn render_todoist_sync_action(&self, f: &mut ratatui::Frame, area: Rect) {
        let border_color = if self.pane == Pane::Center {
            self.theme.accent
        } else {
            self.theme.text_dim
        };
        let block = Block::default()
            .borders(Borders::ALL)
            .border_set(border::ROUNDED)
            .padding(ratatui::widgets::Padding::horizontal(1))
            .border_style(Style::default().fg(border_color))
            .title(tr!(
                self.lang,
                " Todoist 手动同步 ",
                " Manual Todoist Sync "
            ));
        let Some(config) = &self.todoist_panel.config else {
            f.render_widget(Paragraph::new("Todoist").block(block), area);
            return;
        };
        let dim = Style::default().fg(self.theme.text_dim);
        let lines = vec![
            Line::from(Span::styled(
                tr!(
                    self.lang,
                    "同步此 Horae 配置的 Todoist 项目。",
                    "Sync the Todoist project linked to this Horae profile."
                ),
                Style::default()
                    .fg(self.theme.accent)
                    .add_modifier(Modifier::BOLD),
            )),
            Line::from(""),
            Line::from(vec![
                Span::styled(tr!(self.lang, "项目 ID：", "Project ID: "), dim),
                Span::raw(config.project_id.clone()),
            ]),
            Line::from(vec![
                Span::styled(tr!(self.lang, "Token：", "Token: "), dim),
                Span::styled(
                    format!(
                        "{} ({})",
                        config.token_env,
                        if self.todoist_panel.token_available {
                            tr!(self.lang, "可用", "available")
                        } else {
                            tr!(self.lang, "未设置", "missing")
                        }
                    ),
                    Style::default().fg(if self.todoist_panel.token_available {
                        self.theme.text_success
                    } else {
                        self.theme.text_urgent
                    }),
                ),
            ]),
            Line::from(vec![
                Span::styled(tr!(self.lang, "自动同步：", "Auto-sync: "), dim),
                Span::raw(if config.auto_sync_interval_mins == 0 {
                    tr!(self.lang, "关闭", "off").to_string()
                } else {
                    tr!(
                        self.lang,
                        "每 {} 分钟",
                        "every {} minutes",
                        config.auto_sync_interval_mins
                    )
                }),
            ]),
            Line::from(""),
            Line::from(Span::styled(
                tr!(
                    self.lang,
                    "按 Enter / → 或 y 立即同步；按 ↑ 返回。",
                    "Press Enter / → or y to sync; press ↑ to return."
                ),
                Style::default()
                    .fg(self.theme.hl_fg)
                    .add_modifier(Modifier::BOLD),
            )),
        ];
        f.render_widget(
            Paragraph::new(lines)
                .wrap(ratatui::widgets::Wrap { trim: false })
                .block(block),
            area,
        );
    }

    /// Right pane shows sync status while the virtual Todoist sidebar action is selected.
    fn render_todoist_sync_status(&self, f: &mut ratatui::Frame, area: Rect) {
        let border_color = if self.pane == Pane::Right {
            self.theme.accent
        } else {
            self.theme.text_dim
        };
        let block = Block::default()
            .borders(Borders::ALL)
            .border_set(border::ROUNDED)
            .padding(ratatui::widgets::Padding::horizontal(1))
            .border_style(Style::default().fg(border_color))
            .title(tr!(
                self.lang,
                " Todoist 同步状态 ",
                " Todoist Sync Status "
            ));
        let dim = Style::default().fg(self.theme.text_dim);
        let status = self.todoist_panel.status.as_ref();
        let last_sync = status
            .filter(|s| s.last_sync_at > 0)
            .map(|s| horae_core::time::format_local(Some(s.last_sync_at)))
            .unwrap_or_else(|| tr!(self.lang, "尚未同步", "Never synced").to_string());
        let mut lines = vec![
            Line::from(vec![
                Span::styled(tr!(self.lang, "最近同步：", "Last sync: "), dim),
                Span::raw(last_sync),
            ]),
            Line::from(vec![
                Span::styled(tr!(self.lang, "未解决冲突：", "Open conflicts: "), dim),
                Span::styled(
                    self.todoist_panel.conflicts.len().to_string(),
                    Style::default().fg(if self.todoist_panel.conflicts.is_empty() {
                        self.theme.text_success
                    } else {
                        self.theme.text_urgent
                    }),
                ),
            ]),
        ];
        if self.todoist_panel.auto_sync_rx.is_some() {
            lines.push(Line::from(Span::styled(
                tr!(self.lang, "正在同步…", "Syncing…"),
                Style::default().fg(self.theme.accent),
            )));
        } else if let Some(status) = status {
            if let Some(error) = &status.last_error {
                lines.push(Line::from(vec![
                    Span::styled(tr!(self.lang, "上次错误：", "Last error: "), dim),
                    Span::styled(error.clone(), Style::default().fg(self.theme.text_urgent)),
                ]));
            } else if status.last_sync_at > 0 {
                lines.push(Line::from(Span::styled(
                    tr!(
                        self.lang,
                        "最近一次同步已完成。",
                        "The most recent sync completed successfully."
                    ),
                    Style::default().fg(self.theme.text_success),
                )));
            }
        }
        f.render_widget(
            Paragraph::new(lines)
                .wrap(ratatui::widgets::Wrap { trim: false })
                .block(block),
            area,
        );
    }

    /// GTD 决策树与五步闭环说明文本（中英双语，精炼版）。
    fn workflow_lines(&self) -> Vec<Line<'static>> {
        use Icon::*;
        let s_step = Style::default()
            .fg(self.theme.accent)
            .add_modifier(Modifier::BOLD);
        let s_dim = Style::default().fg(self.theme.text_dim);
        let s_map = Style::default().fg(self.theme.hl_fg);
        let s_urgent = Style::default()
            .fg(self.theme.text_urgent)
            .add_modifier(Modifier::BOLD);
        let s_success = Style::default()
            .fg(self.theme.text_success)
            .add_modifier(Modifier::BOLD);
        let s_bold = Style::default().add_modifier(Modifier::BOLD);

        let step = |s: &'static str| Span::styled(s.to_string(), s_step);
        let dim = |s: &'static str| Span::styled(s.to_string(), s_dim);
        let map = |s: &'static str| Span::styled(s.to_string(), s_map);
        let urgent = |s: &'static str| Span::styled(s.to_string(), s_urgent);

        let mut lines: Vec<Line> = Vec::new();

        // 1. 收集
        lines.push(Line::from(vec![
            Span::styled(format!("{} ", self.icon(Inbox)), s_step),
            step(tr!(self.lang, "1. 收集 (Capture)", "1. Capture")),
        ]));
        lines.push(Line::from(vec![
            dim("   "),
            Span::styled(
                tr!(
                    self.lang,
                    "杂事 100% 入收件箱 (",
                    "Capture 100% stuff into Inbox ("
                ),
                s_dim,
            ),
            map(tr!(self.lang, "1 / a", "1 / a")),
            Span::styled(
                tr!(self.lang, ")，清空大脑，不留杂念。", "). Free your mind."),
                s_dim,
            ),
        ]));
        lines.push(Line::from(""));

        // 2. 厘清与决策树
        lines.push(Line::from(vec![
            Span::styled(format!("{} ", self.icon(Next)), s_step),
            step(tr!(self.lang, "2. 厘清 (Clarify)", "2. Clarify")),
            dim("  ──  "),
            Span::styled(
                tr!(self.lang, "逐条判定：是否可行动？", "Is it actionable?"),
                s_bold,
            ),
        ]));
        // 不可行动
        lines.push(Line::from(vec![
            dim(tr!(self.lang, "   ├── 否 (No)  ──→ ", "   ├── No → ")),
            urgent(tr!(self.lang, "🗑 归档", "🗑 Archive")),
            dim(tr!(self.lang, " (8/A)  ·  ", " (8/A)  ·  ")),
            map(tr!(self.lang, "💡 将来也许", "💡 Someday")),
            dim(tr!(self.lang, " (5/s)  ·  ", " (5/s)  ·  ")),
            map(tr!(self.lang, "📚 参考资料", "📚 Reference")),
            dim(tr!(self.lang, " (6/0)", " (6/0)")),
        ]));
        // 可行动
        lines.push(Line::from(vec![
            dim(tr!(self.lang, "   └── 是 (Yes) ──→ ", "   └── Yes → ")),
            Span::styled(
                tr!(
                    self.lang,
                    "多步骤立项目 (Shift+C 检查单)",
                    "Multi-step? Project + Checklist (Shift+C)"
                ),
                s_success,
            ),
        ]));
        lines.push(Line::from(vec![
            dim(tr!(
                self.lang,
                "       ├── 耗时 < 2分钟 → ⚡ ",
                "       ├── < 2 min → ⚡ "
            )),
            urgent(tr!(
                self.lang,
                "立即做完 (两分钟原则)",
                "Do it now (2-Minute Rule)"
            )),
        ]));
        lines.push(Line::from(vec![
            dim(tr!(
                self.lang,
                "       ├── 委派他人 → 👥 ",
                "       ├── Delegate → 👥 "
            )),
            map(tr!(self.lang, "等待中 (3/w)", "Waiting For (3/w)")),
        ]));
        lines.push(Line::from(vec![dim(tr!(
            self.lang,
            "       └── 延迟/我来做 (Defer/Do):",
            "       └── Defer/Do:"
        ))]));
        lines.push(Line::from(vec![
            dim(tr!(
                self.lang,
                "           ├── 固定时间 → 📅 ",
                "           ├── Specific time → 📅 "
            )),
            map(tr!(
                self.lang,
                "已排程 (4/~/* 习惯循环)",
                "Scheduled (4/~/* Habits)"
            )),
        ]));
        lines.push(Line::from(vec![
            dim(tr!(
                self.lang,
                "           └── 尽快执行 → 🎯 ",
                "           └── ASAP → 🎯 "
            )),
            map(tr!(
                self.lang,
                "下一步行动 (2/Enter)",
                "Next Actions (2/Enter)"
            )),
        ]));
        lines.push(Line::from(""));

        // 3. 组织
        lines.push(Line::from(vec![
            Span::styled(format!("{} ", self.icon(Scheduled)), s_step),
            step(tr!(self.lang, "3. 组织 (Organize)", "3. Organize")),
        ]));
        lines.push(Line::from(vec![
            dim("   "),
            Span::styled(
                tr!(
                    self.lang,
                    "情境标签 (@work/@focus) 与 任务优先级 (!high/!medium/!low 或 !1/!2/!3)。",
                    "Context tags (@work/@focus) & task priority (!high/!medium/!low or !1/!2/!3)."
                ),
                s_dim,
            ),
        ]));
        lines.push(Line::from(""));

        // 4. 回顾
        lines.push(Line::from(vec![
            Span::styled(format!("{} ", self.icon(Review)), s_step),
            step(tr!(self.lang, "4. 回顾 (Reflect)", "4. Reflect")),
        ]));
        lines.push(Line::from(vec![
            dim("   "),
            Span::styled(
                tr!(
                    self.lang,
                    "晨间 horae do 智能聚焦  ·  晚间清零 (Inbox Zero)  ·  周末按 r 周回顾。",
                    "Morning horae do  ·  Evening Inbox Zero  ·  Weekly review (r)."
                ),
                s_dim,
            ),
        ]));
        lines.push(Line::from(""));

        // 5. 执行
        lines.push(Line::from(vec![
            Span::styled(format!("{} ", self.icon(Done)), s_step),
            step(tr!(self.lang, "5. 执行 (Engage)", "5. Engage")),
        ]));
        lines.push(Line::from(vec![
            dim("   "),
            Span::styled(
                tr!(
                    self.lang,
                    "四维选事法则 (情境 / 时间 / 精力 / 优先级)  ·  按 P 开启番茄专注钟。",
                    "Pick actions by 4-criteria (Context/Time/Energy/Priority)  ·  P for Pomodoro."
                ),
                s_dim,
            ),
        ]));
        lines.push(Line::from(""));

        lines.push(Line::from(Span::styled(
            tr!(
                self.lang,
                "💡 提示：按 h/l 切换面板，按 j/k 滚动，按 g/G 置顶/置底。",
                "Tip: press h/l to switch panels, j/k to scroll, g/G for top/bottom."
            ),
            s_dim,
        )));

        lines
    }

    /// GTD 哲学与 David Allen 介绍（右侧面板）。
    fn render_workflow_side(&self, f: &mut ratatui::Frame, area: Rect) {
        let border_color = if self.pane == Pane::Right {
            self.theme.accent
        } else {
            self.theme.text_dim
        };
        let title = tr!(
            self.lang,
            " David Allen · GTD 核心哲学 ",
            " David Allen · GTD Philosophy "
        );
        let lines = self.workflow_side_lines();
        let content_h = area.height.saturating_sub(2) as usize;
        let top_pad = if content_h > lines.len() {
            ((content_h - lines.len()) / 3).min(3) as u16
        } else {
            0
        };
        let block = Block::default()
            .borders(Borders::ALL)
            .border_set(border::ROUNDED)
            .padding(ratatui::widgets::Padding::new(1, 1, top_pad, 0))
            .border_style(Style::default().fg(border_color))
            .title(title);
        let usable_h = content_h.saturating_sub(top_pad as usize);
        let scroll = self
            .workflow_side_scroll
            .min(lines.len().saturating_sub(usable_h));
        f.render_widget(
            Paragraph::new(lines)
                .block(block)
                .wrap(ratatui::widgets::Wrap { trim: false })
                .scroll((scroll as u16, 0)),
            area,
        );
    }

    /// David Allen 介绍与 GTD 核心哲学文本（中英双语，100 字精炼版）。
    #[allow(clippy::vec_init_then_push)]
    fn workflow_side_lines(&self) -> Vec<Line<'static>> {
        let s_sec = Style::default()
            .fg(self.theme.accent)
            .add_modifier(Modifier::BOLD);
        let s_quote_title = Style::default()
            .fg(self.theme.rrule_fg)
            .add_modifier(Modifier::BOLD);
        let s_quote_text = Style::default()
            .fg(self.theme.text_urgent)
            .add_modifier(Modifier::ITALIC);
        let s_dim = Style::default().fg(self.theme.text_dim);
        let s_bold = Style::default().add_modifier(Modifier::BOLD);

        let mut lines: Vec<Line> = Vec::new();

        // 导师简介
        lines.push(Line::from(Span::styled(
            tr!(self.lang, "◆ 导师简介 (About)", "◆ About David Allen"),
            s_sec,
        )));
        lines.push(Line::from(vec![
            Span::styled(
                tr!(
                    self.lang,
                    "David Allen (1945~)：",
                    "David Allen (born 1945): "
                ),
                s_bold,
            ),
            Span::styled(
                tr!(
                    self.lang,
                    "GTD (Getting Things Done / 尽管去做) 创始人，全球顶尖效能导师，《时代周刊》效率大师。",
                    "Creator of Getting Things Done (GTD) and world-renowned productivity pioneer."
                ),
                s_dim,
            ),
        ]));
        lines.push(Line::from(""));

        // 核心哲学
        lines.push(Line::from(Span::styled(
            tr!(
                self.lang,
                "◆ 核心心法 (Core Principles)",
                "◆ Core Principles"
            ),
            s_sec,
        )));
        lines.push(Line::from(""));

        // 心法 1：大脑是 CPU 不是硬盘
        lines.push(Line::from(vec![
            Span::styled("🧠 ", s_bold),
            Span::styled(
                tr!(
                    self.lang,
                    "大脑是 CPU，不是硬盘",
                    "Mind for ideas, not holding them"
                ),
                s_quote_title,
            ),
        ]));
        lines.push(Line::from(vec![
            Span::raw("   "),
            Span::styled(
                tr!(
                    self.lang,
                    "“Your mind is for having ideas, not holding them.”",
                    "“Your mind is for having ideas, not holding them.”"
                ),
                s_quote_text,
            ),
        ]));
        lines.push(Line::from(vec![
            Span::raw("   "),
            Span::styled(
                tr!(
                    self.lang,
                    "将一切杂事 100% 外部化到系统，彻底清空工作记忆与认知负荷。",
                    "Externalize all loops to system to free mental bandwidth and stress."
                ),
                s_dim,
            ),
        ]));
        lines.push(Line::from(""));

        // 心法 2：心如止水
        lines.push(Line::from(vec![
            Span::styled("🌊 ", s_bold),
            Span::styled(
                tr!(self.lang, "心如止水 (Mind Like Water)", "Mind Like Water"),
                s_quote_title,
            ),
        ]));
        lines.push(Line::from(vec![
            Span::raw("   "),
            Span::styled(
                tr!(
                    self.lang,
                    "对纷至沓来的事务恰如其分地反应，事毕即复归平静与深度专注。",
                    "Respond appropriately to input, then return to calm and deep focus."
                ),
                s_dim,
            ),
        ]));
        lines.push(Line::from(""));

        // 心法 3：两分钟原则
        lines.push(Line::from(vec![
            Span::styled("⚡ ", s_bold),
            Span::styled(
                tr!(self.lang, "两分钟原则 (2-Minute Rule)", "2-Minute Rule"),
                s_quote_title,
            ),
        ]));
        lines.push(Line::from(vec![
            Span::raw("   "),
            Span::styled(
                tr!(
                    self.lang,
                    "耗时 < 2 分钟的事立即动手做完，不留任何推迟、排程与记录开销。",
                    "If an action takes less than 2 minutes, do it immediately."
                ),
                s_dim,
            ),
        ]));
        lines.push(Line::from(""));

        // 心法 4：聚焦物理下一步
        lines.push(Line::from(vec![
            Span::styled("🎯 ", s_bold),
            Span::styled(
                tr!(
                    self.lang,
                    "明确物理下一步 (Next Physical Action)",
                    "Next Physical Action"
                ),
                s_quote_title,
            ),
        ]));
        lines.push(Line::from(vec![
            Span::raw("   "),
            Span::styled(
                tr!(
                    self.lang,
                    "拖延往往源于步骤模糊。将复杂任务拆解为无需思考即可执行的第一步。",
                    "Clarify the immediate next visible physical activity to eliminate friction."
                ),
                s_dim,
            ),
        ]));
        lines.push(Line::from(""));

        // 心法 5：多维高度俯瞰
        lines.push(Line::from(vec![
            Span::styled("🔭 ", s_bold),
            Span::styled(
                tr!(
                    self.lang,
                    "多维专注高度 (Horizons of Focus)",
                    "Horizons of Focus"
                ),
                s_quote_title,
            ),
        ]));
        lines.push(Line::from(vec![
            Span::raw("   "),
            Span::styled(
                tr!(
                    self.lang,
                    "5万英尺(愿景与人生目标) → 跑道(日常微行动)，自上而下对齐，自下而上掌控。",
                    "50,000 ft (Vision) to Runway (Actions) — align top-down, control bottom-up."
                ),
                s_dim,
            ),
        ]));

        lines
    }

    fn render_detail(&mut self, f: &mut ratatui::Frame, area: ratatui::layout::Rect) {
        if self.sidebar_sync_selected {
            self.render_todoist_sync_status(f, area);
            return;
        }
        if self.view == View::Workflow {
            self.render_workflow_side(f, area);
            return;
        }
        let border_color = if self.pane == Pane::Right {
            self.theme.accent
        } else {
            self.theme.text_dim
        };

        if self.view == View::Settings {
            let block = Block::default()
                .borders(Borders::ALL)
                .border_set(border::ROUNDED)
                .padding(ratatui::widgets::Padding::horizontal(1))
                .border_style(Style::default().fg(border_color))
                .title(tr!(self.lang, " 设置与安全 ", " Settings & Security "));

            let selected_profile = self.items.get(self.selected).map(|r| r.title.clone());
            let mut lines = vec![Line::from(vec![
                Span::styled(
                    tr!(self.lang, "当前配置: ", "Current Profile: "),
                    Style::default()
                        .fg(self.theme.text_dim)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    self.profile_name.clone(),
                    Style::default()
                        .fg(self.theme.accent)
                        .add_modifier(Modifier::BOLD),
                ),
            ])];

            if let Some(ref prof) = selected_profile {
                if prof != &self.profile_name {
                    lines.push(Line::from(vec![
                        Span::styled(
                            tr!(self.lang, "选中配置: ", "Selected Profile: "),
                            Style::default().fg(self.theme.text_dim),
                        ),
                        Span::styled(prof.clone(), Style::default().fg(self.theme.fg)),
                    ]));
                }
            }

            lines.push(Line::from(""));
            lines.push(Line::from(vec![Span::styled(
                tr!(self.lang, "Todoist 双向同步", "Todoist Sync"),
                Style::default()
                    .fg(self.theme.accent)
                    .add_modifier(Modifier::BOLD),
            )]));
            if let Some(todoist) = &self.todoist_panel.config {
                lines.push(Line::from(vec![
                    Span::styled(
                        tr!(self.lang, "• 项目: ", "• Project: "),
                        Style::default().fg(self.theme.text_dim),
                    ),
                    Span::styled(
                        todoist.project_id.clone(),
                        Style::default().fg(self.theme.fg),
                    ),
                ]));
                lines.push(Line::from(vec![
                    Span::styled(
                        tr!(self.lang, "• Token 环境变量: ", "• Token env: "),
                        Style::default().fg(self.theme.text_dim),
                    ),
                    Span::styled(
                        format!(
                            "{} ({})",
                            todoist.token_env,
                            if self.todoist_panel.token_available {
                                tr!(self.lang, "可用", "available")
                            } else {
                                tr!(self.lang, "未设置", "missing")
                            }
                        ),
                        Style::default().fg(if self.todoist_panel.token_available {
                            self.theme.text_success
                        } else {
                            self.theme.text_urgent
                        }),
                    ),
                ]));
                let status = self.todoist_panel.status.as_ref();
                let last_sync = status
                    .filter(|status| status.last_sync_at > 0)
                    .map(|status| horae_core::time::format_local(Some(status.last_sync_at)))
                    .unwrap_or_else(|| tr!(self.lang, "尚未同步", "Never synced").to_string());
                lines.push(Line::from(vec![
                    Span::styled(
                        tr!(self.lang, "• 最近同步: ", "• Last sync: "),
                        Style::default().fg(self.theme.text_dim),
                    ),
                    Span::styled(last_sync, Style::default().fg(self.theme.fg)),
                ]));
                lines.push(Line::from(vec![
                    Span::styled(
                        tr!(self.lang, "• 自动同步: ", "• Auto-sync: "),
                        Style::default().fg(self.theme.text_dim),
                    ),
                    Span::styled(
                        if todoist.auto_sync_interval_mins == 0 {
                            tr!(self.lang, "关闭", "off").to_string()
                        } else {
                            tr!(
                                self.lang,
                                "每 {} 分钟（Horae 运行时）",
                                "every {} min (while Horae is open)",
                                todoist.auto_sync_interval_mins
                            )
                        },
                        Style::default().fg(self.theme.fg),
                    ),
                ]));
                if let Some(status) = status {
                    if status.last_sync_at > 0 {
                        let result = if status.last_error.is_some() {
                            tr!(self.lang, "失败（查看提示）", "Failed (see message)").to_string()
                        } else {
                            tr!(
                                self.lang,
                                "导入 {} · 更新 {} · 推送 {}",
                                "{} imported · {} updated · {} pushed",
                                status.imported,
                                status.updated,
                                status.pushed
                            )
                        };
                        lines.push(Line::from(vec![
                            Span::styled(
                                tr!(self.lang, "• 结果: ", "• Result: "),
                                Style::default().fg(self.theme.text_dim),
                            ),
                            Span::styled(
                                result,
                                Style::default().fg(if status.last_error.is_some() {
                                    self.theme.text_urgent
                                } else {
                                    self.theme.text_success
                                }),
                            ),
                        ]));
                    }
                }
                let conflict_count = self.todoist_panel.conflicts.len();
                lines.push(Line::from(vec![
                    Span::styled(
                        tr!(self.lang, "• 待处理冲突: ", "• Open conflicts: "),
                        Style::default().fg(self.theme.text_dim),
                    ),
                    Span::styled(
                        conflict_count.to_string(),
                        Style::default().fg(if conflict_count == 0 {
                            self.theme.text_success
                        } else {
                            self.theme.text_urgent
                        }),
                    ),
                ]));
            } else {
                lines.push(Line::from(Span::styled(
                    tr!(
                        self.lang,
                        "尚未配置。Token 只从环境变量读取。",
                        "Not configured. Token is read from an environment variable."
                    ),
                    Style::default().fg(self.theme.text_dim),
                )));
            }

            lines.push(Line::from(""));
            lines.push(Line::from(vec![Span::styled(
                tr!(self.lang, "系统偏好设置", "System Preferences"),
                Style::default()
                    .fg(self.theme.accent)
                    .add_modifier(Modifier::BOLD),
            )]));
            lines.push(Line::from(vec![
                Span::styled(
                    tr!(self.lang, "• 提示音效: ", "• Sound Effects: "),
                    Style::default().fg(self.theme.text_dim),
                ),
                if self.sound_enabled {
                    Span::styled(
                        tr!(self.lang, "已开启 (默认)", "Enabled (Default)"),
                        Style::default()
                            .fg(self.theme.text_success)
                            .add_modifier(Modifier::BOLD),
                    )
                } else {
                    Span::styled(
                        tr!(self.lang, "已关闭 (静音)", "Disabled (Muted)"),
                        Style::default().fg(self.theme.text_dim),
                    )
                },
            ]));

            lines.push(Line::from(""));
            lines.push(Line::from(vec![Span::styled(
                tr!(self.lang, "数据安全保护", "Data Security"),
                Style::default()
                    .fg(self.theme.accent)
                    .add_modifier(Modifier::BOLD),
            )]));
            lines.push(Line::from(vec![
                Span::styled(
                    tr!(self.lang, "• 密码保护模式: ", "• Password Mode: "),
                    Style::default().fg(self.theme.text_dim),
                ),
                if self.password_enabled {
                    Span::styled(
                        tr!(self.lang, "已启用 (受保护)", "Enabled (Protected)"),
                        Style::default()
                            .fg(self.theme.text_success)
                            .add_modifier(Modifier::BOLD),
                    )
                } else {
                    Span::styled(
                        tr!(self.lang, "未启用 (默认)", "Disabled (Default)"),
                        Style::default().fg(self.theme.text_dim),
                    )
                },
            ]));

            lines.push(Line::from(""));
            lines.push(Line::from(vec![Span::styled(
                tr!(self.lang, "快捷操作：", "Actions:"),
                Style::default()
                    .fg(self.theme.text_dim)
                    .add_modifier(Modifier::BOLD),
            )]));
            lines.push(Line::from(vec![
                Span::styled(" [o] ", Style::default().fg(self.theme.accent)),
                Span::styled(
                    tr!(self.lang, "配置 Todoist 项目", "Configure Todoist project"),
                    Style::default().fg(self.theme.fg),
                ),
            ]));
            lines.push(Line::from(vec![
                Span::styled(" [y] ", Style::default().fg(self.theme.accent)),
                Span::styled(
                    tr!(self.lang, "立即同步", "Sync now"),
                    Style::default().fg(self.theme.fg),
                ),
            ]));
            lines.push(Line::from(vec![
                Span::styled(" [c] ", Style::default().fg(self.theme.accent)),
                Span::styled(
                    tr!(self.lang, "查看/处理冲突", "View/resolve conflicts"),
                    Style::default().fg(self.theme.fg),
                ),
            ]));
            lines.push(Line::from(vec![
                Span::styled(" [b] ", Style::default().fg(self.theme.accent)),
                Span::styled(
                    if self.sound_enabled {
                        tr!(self.lang, "关闭音效提示", "Disable Sound Effects")
                    } else {
                        tr!(self.lang, "开启音效提示", "Enable Sound Effects")
                    },
                    Style::default().fg(self.theme.fg),
                ),
            ]));
            lines.push(Line::from(vec![
                Span::styled(" [p] ", Style::default().fg(self.theme.accent)),
                Span::styled(
                    if self.password_enabled {
                        tr!(self.lang, "关闭/修改密码", "Disable/Change Password")
                    } else {
                        tr!(self.lang, "开启密码保护模式", "Enable Password Mode")
                    },
                    Style::default().fg(self.theme.fg),
                ),
            ]));
            lines.push(Line::from(vec![
                Span::styled(" [n] ", Style::default().fg(self.theme.accent)),
                Span::styled(
                    tr!(self.lang, "新建配置", "New Profile"),
                    Style::default().fg(self.theme.fg),
                ),
            ]));
            lines.push(Line::from(vec![
                Span::styled(" [r] ", Style::default().fg(self.theme.accent)),
                Span::styled(
                    tr!(self.lang, "重命名配置", "Rename Profile"),
                    Style::default().fg(self.theme.fg),
                ),
            ]));
            lines.push(Line::from(vec![
                Span::styled(" [d] ", Style::default().fg(self.theme.accent)),
                Span::styled(
                    tr!(self.lang, "删除配置", "Delete Profile"),
                    Style::default().fg(self.theme.fg),
                ),
            ]));
            lines.push(Line::from(vec![
                Span::styled(" [s] ", Style::default().fg(self.theme.accent)),
                Span::styled(
                    tr!(self.lang, "设为默认配置", "Set as Default"),
                    Style::default().fg(self.theme.fg),
                ),
            ]));

            let content_width = area.width.saturating_sub(4);
            let content_height = area.height.saturating_sub(2) as usize;
            let content_width = content_width.max(1) as usize;
            let rendered_lines: usize = lines
                .iter()
                .map(|line| {
                    let width: usize = line
                        .spans
                        .iter()
                        .map(|span| UnicodeWidthStr::width(span.content.as_ref()))
                        .sum();
                    width.saturating_add(content_width - 1) / content_width
                })
                .map(|wrapped| wrapped.max(1))
                .sum();
            let max_scroll = rendered_lines.saturating_sub(content_height);
            let scroll = self.detail_scroll.min(max_scroll);
            self.detail_scroll = scroll;
            let para = Paragraph::new(lines)
                .block(block)
                .scroll((scroll.min(u16::MAX as usize) as u16, 0));
            f.render_widget(para, area);
            return;
        }

        let block = Block::default()
            .borders(Borders::ALL)
            .border_set(border::ROUNDED)
            .padding(ratatui::widgets::Padding::horizontal(1))
            .border_style(Style::default().fg(border_color));

        match &self.detail {
            None => {
                let empty_para = Paragraph::new(tr!(self.lang, " 未选中任务", " No task selected"))
                    .style(Style::default().fg(self.theme.text_dim))
                    .block(block.title(tr!(self.lang, " 任务详情 ", " Task Details ")));
                f.render_widget(empty_para, area);
            }
            Some(d) => {
                let lines = self.detail_lines(d, area.width, area.height);
                let content_h = area.height.saturating_sub(2) as usize;
                let max_scroll = lines.len().saturating_sub(content_h);
                let scroll = self.detail_scroll.min(max_scroll);
                self.detail_scroll = scroll;

                let title = if max_scroll > 0 {
                    let pct = if max_scroll == 0 {
                        100
                    } else {
                        ((scroll as f64 / max_scroll as f64) * 100.0).round() as usize
                    };
                    let hint = if self.pane == Pane::Right {
                        let z_action = match self.timeline_mode {
                            crate::tui::app::TimelineViewMode::Compact => {
                                tr!(self.lang, "Z 里程碑", "Z milestones")
                            }
                            crate::tui::app::TimelineViewMode::Milestones => {
                                tr!(self.lang, "Z 全量", "Z full")
                            }
                            crate::tui::app::TimelineViewMode::Full => {
                                tr!(self.lang, "Z 折叠", "Z fold")
                            }
                        };
                        tr!(
                            self.lang,
                            " · j/k 滚动 · z 备注 · {}",
                            " · j/k scroll · z notes · {}",
                            z_action
                        )
                    } else {
                        tr!(self.lang, " · 按 l 聚焦滚动", " · press l to scroll").to_string()
                    };
                    format!(
                        "{} ({}%{}) ",
                        tr!(self.lang, " 任务详情", " Task Details"),
                        pct,
                        hint
                    )
                } else if self.pane == Pane::Right {
                    let z_action = match self.timeline_mode {
                        crate::tui::app::TimelineViewMode::Compact => {
                            tr!(self.lang, "Z 里程碑", "Z milestones")
                        }
                        crate::tui::app::TimelineViewMode::Milestones => {
                            tr!(self.lang, "Z 全量", "Z full")
                        }
                        crate::tui::app::TimelineViewMode::Full => {
                            tr!(self.lang, "Z 折叠", "Z fold")
                        }
                    };
                    tr!(
                        self.lang,
                        " 任务详情 (· z 备注 · {}) ",
                        " Task Details (· z notes · {}) ",
                        z_action
                    )
                } else {
                    tr!(self.lang, " 任务详情 ", " Task Details ").to_string()
                };

                let para = Paragraph::new(lines)
                    .style(Style::default().fg(self.theme.fg))
                    .block(block.title(title))
                    .scroll((scroll as u16, 0))
                    .wrap(ratatui::widgets::Wrap { trim: false });
                f.render_widget(para, area);
            }
        }
    }
}

mod banners;
pub(crate) mod detail;
pub(crate) mod focus;
mod help;
mod input;
pub(crate) mod markdown;
mod popups;
