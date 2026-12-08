//! 图标系统：Nerd Font 字形 + 纯 ASCII 回退。
//!
//! 选择顺序：环境变量 `HORAE_ICONS`（nerd|ascii）→ settings 表 `icons` 键
//! → 自动探测（`fc-list` 输出含 "nerd" 即认为装了 Nerd Font）。
//! 探测失败（无 fontconfig / 非桌面环境）一律回退 ASCII，保证不出现豆腐块。

use rusqlite::Connection;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum IconStyle {
    Nerd,
    Ascii,
}

/// 所有会出现在界面上的图标种类。ASCII 回退全部是宽度为 1 的字符，
/// 与 `visual_len` 的对齐假设保持一致。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Icon {
    Inbox,
    Today,
    Tomorrow,
    Next,
    Waiting,
    Scheduled,
    Someday,
    Reference,
    Done,
    Review,
    Archived,
    Tags,
    Quotes,
    Settings,
    Sync,
    /// GTD 工作流说明视图
    Workflow,
    /// 当前选中行的前缀标记（Nerd: 󰄾）
    Active,
    GroupDay,
    GroupActive,
    GroupWaiting,
    GroupArchive,
    GroupModules,
    GroupKeys,
    /// 番茄钟计数
    Tomato,
    /// 每日成就结清标记
    Achievement,
    /// 时间线（类 Git 提交图谱）
    Timeline,
    /// 语音录入麦克风标记
    Voice,
}

impl IconStyle {
    /// env 覆盖 > settings 持久化值 > 自动探测。
    pub fn load(conn: &Connection) -> Self {
        match std::env::var("HORAE_ICONS").as_deref() {
            Ok("nerd") => return Self::Nerd,
            Ok("ascii") => return Self::Ascii,
            _ => {}
        }
        if let Ok(Some(v)) = horae_core::repo::settings::get(conn, "icons") {
            match v.as_str() {
                "nerd" => return Self::Nerd,
                "ascii" => return Self::Ascii,
                _ => {}
            }
        }
        let style = if nerd_font_detected() {
            Self::Nerd
        } else {
            Self::Ascii
        };
        let _ = horae_core::repo::settings::set(conn, "icons", style.key());
        style
    }

    /// 从已缓存的 settings 映射表构造，未命中时回退自动探测并回写。
    pub fn from_map(map: &std::collections::HashMap<String, String>, conn: &Connection) -> Self {
        match std::env::var("HORAE_ICONS").as_deref() {
            Ok("nerd") => return Self::Nerd,
            Ok("ascii") => return Self::Ascii,
            _ => {}
        }
        if let Some(v) = map.get("icons") {
            match v.as_str() {
                "nerd" => return Self::Nerd,
                "ascii" => return Self::Ascii,
                _ => {}
            }
        }
        let style = if nerd_font_detected() {
            Self::Nerd
        } else {
            Self::Ascii
        };
        let _ = horae_core::repo::settings::set(conn, "icons", style.key());
        style
    }

    /// 写回 settings 表的规范值。
    pub fn key(self) -> &'static str {
        match self {
            Self::Nerd => "nerd",
            Self::Ascii => "ascii",
        }
    }
}

static NERD_DETECTED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();

fn nerd_font_detected() -> bool {
    *NERD_DETECTED.get_or_init(|| {
        // 1. 快速路径：扫描标准字体目录（纯文件系统检查，微秒级，不 spawn 外部进程）
        if fast_check_nerd_font() {
            return true;
        }
        // 2. 回退路径：若快速路径未命中，调用 fc-list 探测（只查询 family 字段减少开销）
        match std::process::Command::new("fc-list")
            .args([":", "family"])
            .output()
        {
            Ok(out) => {
                out.status.success()
                    && String::from_utf8_lossy(&out.stdout)
                        .to_ascii_lowercase()
                        .contains("nerd")
            }
            Err(_) => false,
        }
    })
}

pub(crate) fn fast_check_nerd_font() -> bool {
    fn check_dir(p: &std::path::Path, depth: usize, max_depth: usize) -> bool {
        if depth > max_depth {
            return false;
        }
        if let Ok(entries) = std::fs::read_dir(p) {
            for entry in entries.flatten() {
                let name = entry.file_name();
                let s = name.to_string_lossy().to_ascii_lowercase();
                if s.contains("nerd") || s.ends_with("-nf") {
                    return true;
                }
                if let Ok(ft) = entry.file_type() {
                    if ft.is_dir() && check_dir(&entry.path(), depth + 1, max_depth) {
                        return true;
                    }
                }
            }
        }
        false
    }

    let mut font_dirs = vec![
        std::path::PathBuf::from("/usr/share/fonts"),
        std::path::PathBuf::from("/usr/local/share/fonts"),
        std::path::PathBuf::from("/Library/Fonts"),
        std::path::PathBuf::from("/System/Library/Fonts"),
    ];
    if let Ok(home) = std::env::var("HOME") {
        let home_path = std::path::PathBuf::from(home);
        font_dirs.push(home_path.join(".local/share/fonts"));
        font_dirs.push(home_path.join(".fonts"));
        font_dirs.push(home_path.join("Library/Fonts"));
    }
    #[cfg(windows)]
    {
        if let Ok(windir) = std::env::var("WINDIR") {
            font_dirs.push(std::path::PathBuf::from(windir).join("Fonts"));
        }
        if let Ok(localappdata) = std::env::var("LOCALAPPDATA") {
            font_dirs
                .push(std::path::PathBuf::from(localappdata).join("Microsoft\\Windows\\Fonts"));
        }
    }

    font_dirs.iter().any(|d| check_dir(d, 0, 2))
}

/// 返回某图标在指定风格下的字形。Nerd 列沿用原 render.rs 的私有区字形；
/// ASCII 列只用纯 ASCII，保证任何字体都不缺字且视觉宽度恒为 1。
pub fn glyph(kind: Icon, style: IconStyle) -> &'static str {
    use Icon::*;
    match style {
        IconStyle::Nerd => match kind {
            Inbox => "\u{f01c}",
            Today => "\u{f005}",
            Tomorrow => "\u{f133}",
            Next => "\u{f0a9}",
            Waiting => "\u{f252}",
            Scheduled => "\u{f073}",
            Someday => "\u{f0eb}",
            Reference => "\u{f02d}",
            Done => "\u{f058}",
            Review => "\u{f021}",
            Archived => "\u{f187}",
            Tags => "\u{f02b}",
            Quotes => "\u{f10d}",
            Settings => "\u{f013}",
            Sync => "\u{f021}",
            Workflow => "\u{f0e8}",
            Active => "\u{f013e}",
            GroupDay => "\u{f017}",
            GroupActive => "\u{f192}",
            GroupWaiting => "\u{f10c}",
            GroupArchive => "\u{f187}",
            GroupModules => "\u{f009}",
            GroupKeys => "\u{f0eb}",
            Tomato => "\u{f2f2}",
            Achievement => "\u{f05e0}",
            Timeline => "\u{f418}",
            Voice => "\u{f130}",
        },
        IconStyle::Ascii => match kind {
            Inbox => "I",
            Today => "T",
            Tomorrow => "t",
            Next => "N",
            Waiting => "W",
            Scheduled => "S",
            Someday => "?",
            Reference => "R",
            Done => "X",
            Review => "^",
            Archived => "#",
            Tags => "@",
            Quotes => "\"",
            Settings => "*",
            Sync => "Y",
            Workflow => "G",
            Active => ">",
            GroupDay | GroupActive | GroupWaiting | GroupArchive | GroupModules | GroupKeys => "",
            Tomato => "o",
            Achievement => "!",
            Timeline => "~",
            Voice => "V",
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ascii_fallback_is_single_width_ascii() {
        let kinds = [
            Icon::Inbox,
            Icon::Today,
            Icon::Tomorrow,
            Icon::Next,
            Icon::Waiting,
            Icon::Scheduled,
            Icon::Someday,
            Icon::Reference,
            Icon::Done,
            Icon::Review,
            Icon::Archived,
            Icon::Tags,
            Icon::Quotes,
            Icon::Settings,
            Icon::Sync,
            Icon::Workflow,
            Icon::Active,
            Icon::Tomato,
            Icon::Achievement,
            Icon::Timeline,
            Icon::Voice,
        ];
        for k in kinds {
            let g = glyph(k, IconStyle::Ascii);
            assert!(g.is_ascii(), "{k:?} 回退应全 ASCII，实际 {g:?}");
            assert_eq!(g.chars().count(), 1, "{k:?} 回退应为单字符，实际 {g:?}");
        }

        // 视图图标彼此可区分（大小写也算不同，如 Today=T / Tomorrow=t）
        let mut glyphs: Vec<_> = kinds.iter().map(|k| glyph(*k, IconStyle::Ascii)).collect();
        let n = glyphs.len();
        glyphs.sort_unstable();
        glyphs.dedup();
        assert_eq!(glyphs.len(), n, "视图 ASCII 回退图标不得重复");
    }

    #[test]
    fn group_prefixes_are_empty_in_ascii_mode() {
        for k in [
            Icon::GroupDay,
            Icon::GroupActive,
            Icon::GroupWaiting,
            Icon::GroupArchive,
            Icon::GroupModules,
            Icon::GroupKeys,
        ] {
            assert_eq!(glyph(k, IconStyle::Ascii), "");
        }
    }

    #[test]
    fn style_key_round_trips() {
        assert_eq!(IconStyle::Nerd.key(), "nerd");
        assert_eq!(IconStyle::Ascii.key(), "ascii");
    }
}
