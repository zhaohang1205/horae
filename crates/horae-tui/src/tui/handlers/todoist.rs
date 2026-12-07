use super::super::app::{App, Popup, ToastKind};
use anyhow::Result;
use crossterm::event::{KeyCode, KeyEvent};
use horae_core::todoist::ConflictResolution;

impl<'a> App<'a> {
    fn sync_todoist_with_feedback(&mut self) {
        match self.run_todoist_sync() {
            Ok(stats) => self.flash(
                ToastKind::Success,
                tr!(
                    self.lang,
                    "Todoist 同步完成：导入 {}、更新 {}、推送 {}、跳过循环任务 {}、删除远端 {}。",
                    "Todoist sync complete: {} imported, {} updated, {} pushed, {} recurring skipped, {} remote deleted.",
                    stats.imported,
                    stats.updated,
                    stats.pushed,
                    stats.recurring_skipped,
                    stats.remote_deleted
                ),
            ),
            Err(error) => self.flash(
                ToastKind::Error,
                tr!(self.lang, "Todoist 同步失败：{}", "Todoist sync failed: {}", error),
            ),
        }
    }

    pub(super) fn handle_todoist_sync_key(&mut self, key: KeyEvent) -> Result<bool> {
        if !matches!(key.code, KeyCode::Char('y' | 'Y')) || self.todoist_panel.config.is_none() {
            return Ok(false);
        }
        self.sync_todoist_with_feedback();
        Ok(true)
    }

    pub(super) fn handle_sidebar_action_enter(&mut self, key: KeyEvent) -> Result<bool> {
        if !matches!(key.code, KeyCode::Enter | KeyCode::Right)
            || self.pane != super::super::app::Pane::Left
            || !self.sidebar_sync_selected
            || self.todoist_panel.config.is_none()
        {
            return Ok(false);
        }
        self.sync_todoist_with_feedback();
        Ok(true)
    }

    pub(super) fn handle_todoist_popup(&mut self, key: KeyEvent, popup: Popup) -> Result<()> {
        match popup {
            Popup::TodoistConfig {
                mut project_id,
                mut token_env,
                mut focus,
                mut error,
                mut delete_remote_on_archive,
                mut prefer_remote_on_conflict,
                mut prefer_newer_on_conflict,
                mut auto_sync_interval_mins,
            } => {
                match key.code {
                    KeyCode::Esc => return Ok(()),
                    KeyCode::Tab => focus = (focus + 1) % 5,
                    KeyCode::BackTab => focus = (focus + 4) % 5,
                    KeyCode::Enter if focus == 0 => focus = 1,
                    KeyCode::Enter if focus == 1 => focus = 2,
                    KeyCode::Enter if focus == 2 => focus = 3,
                    KeyCode::Enter if focus == 3 => focus = 4,
                    KeyCode::Enter => {
                        match self.save_todoist_config(
                            &project_id,
                            &token_env,
                            delete_remote_on_archive,
                            prefer_remote_on_conflict,
                            prefer_newer_on_conflict,
                            auto_sync_interval_mins,
                        ) {
                            Ok(()) => {
                                self.flash(
                                    ToastKind::Success,
                                    tr!(
                                        self.lang,
                                        "Todoist 配置已保存。",
                                        "Todoist settings saved."
                                    ),
                                );
                                return Ok(());
                            }
                            Err(problem) => error = Some(problem.to_string()),
                        }
                    }
                    KeyCode::Backspace => {
                        if focus == 0 {
                            project_id.pop();
                        } else if focus == 1 {
                            token_env.pop();
                        }
                        error = None;
                    }
                    KeyCode::Char(' ') => {
                        if focus == 2 {
                            delete_remote_on_archive = !delete_remote_on_archive;
                        } else if focus == 3 {
                            (prefer_remote_on_conflict, prefer_newer_on_conflict) =
                                match (prefer_remote_on_conflict, prefer_newer_on_conflict) {
                                    (_, true) => (false, false),
                                    (true, false) => (false, true),
                                    (false, false) => (true, false),
                                };
                        } else if focus == 4 {
                            auto_sync_interval_mins = match auto_sync_interval_mins {
                                0 => 5,
                                5 => 10,
                                10 => 15,
                                15 => 30,
                                _ => 0,
                            };
                        }
                        error = None;
                    }
                    KeyCode::Char(c) if !c.is_control() => {
                        if focus == 0 {
                            project_id.push(c);
                        } else if focus == 1 {
                            token_env.push(c);
                        }
                        error = None;
                    }
                    _ => {}
                }
                self.popup = Some(Popup::TodoistConfig {
                    project_id,
                    token_env,
                    focus,
                    error,
                    delete_remote_on_archive,
                    prefer_remote_on_conflict,
                    prefer_newer_on_conflict,
                    auto_sync_interval_mins,
                });
            }
            Popup::TodoistConflicts { mut selected } => {
                let len = self.todoist_panel.conflicts.len();
                if len == 0 || key.code == KeyCode::Esc {
                    return Ok(());
                }
                match key.code {
                    KeyCode::Char('j') | KeyCode::Down => selected = (selected + 1).min(len - 1),
                    KeyCode::Char('k') | KeyCode::Up => selected = selected.saturating_sub(1),
                    KeyCode::Char('h') | KeyCode::Char('H') => {
                        let id = self.todoist_panel.conflicts[selected].todoist_id.clone();
                        match self.resolve_todoist_conflict(&id, ConflictResolution::KeepHorae) {
                            Ok(Some(_)) => self.flash(
                                ToastKind::Success,
                                tr!(
                                    self.lang,
                                    "已保留 Horae 版本并完成同步。",
                                    "Kept Horae version and synchronized."
                                ),
                            ),
                            Ok(None) => self.flash(
                                ToastKind::Info,
                                tr!(
                                    self.lang,
                                    "已记录选择。请先处理剩余冲突，再同步。",
                                    "Choice saved. Resolve the remaining conflicts, then sync."
                                ),
                            ),
                            Err(error) => self.flash(
                                ToastKind::Error,
                                tr!(
                                    self.lang,
                                    "解决冲突失败：{}",
                                    "Conflict resolution failed: {}",
                                    error
                                ),
                            ),
                        }
                        if self.todoist_panel.conflicts.is_empty() {
                            return Ok(());
                        }
                        selected = selected.min(self.todoist_panel.conflicts.len() - 1);
                    }
                    KeyCode::Char('t') | KeyCode::Char('T') => {
                        let id = self.todoist_panel.conflicts[selected].todoist_id.clone();
                        match self.resolve_todoist_conflict(&id, ConflictResolution::KeepTodoist) {
                            Ok(Some(_)) => self.flash(
                                ToastKind::Success,
                                tr!(
                                    self.lang,
                                    "已采用 Todoist 版本并完成同步。",
                                    "Kept Todoist version and synchronized."
                                ),
                            ),
                            Ok(None) => self.flash(
                                ToastKind::Info,
                                tr!(
                                    self.lang,
                                    "已记录选择。请先处理剩余冲突，再同步。",
                                    "Choice saved. Resolve the remaining conflicts, then sync."
                                ),
                            ),
                            Err(error) => self.flash(
                                ToastKind::Error,
                                tr!(
                                    self.lang,
                                    "解决冲突失败：{}",
                                    "Conflict resolution failed: {}",
                                    error
                                ),
                            ),
                        }
                        if self.todoist_panel.conflicts.is_empty() {
                            return Ok(());
                        }
                        selected = selected.min(self.todoist_panel.conflicts.len() - 1);
                    }
                    _ => {}
                }
                self.popup = Some(Popup::TodoistConflicts { selected });
            }
            _ => unreachable!("only Todoist popups are routed here"),
        }
        Ok(())
    }
}
