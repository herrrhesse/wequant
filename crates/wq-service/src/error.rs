//! Failures as the Python version reports them (base.error_body, details.usage): an ErrorBody of exit code, name,
//! message and located details, each detail with the hint of the rule it breaks.

use std::io;
use std::path::{Path, PathBuf};

use crate::files::{NotWritten, Why, failure, reason};
use crate::hints;
use crate::models::{ErrorBody, ErrorDetail};
use crate::types::{Exit, Loc};

impl ErrorDetail {
    /// A detail at loc, its hint the one hints::hint finds (ErrorDetail's default_factory).
    pub fn new(code: &str, message: impl Into<String>, loc: Vec<Loc>) -> ErrorDetail {
        let message = message.into();
        let hint = hints::hint(code, &loc, &message);
        ErrorDetail {
            code: code.to_string(),
            message,
            loc,
            path: Vec::new(),
            position: None,
            hint,
        }
    }
}

impl ErrorBody {
    /// The body of a failure with exit, message and details (base.error_body).
    pub fn new(exit: Exit, message: impl Into<String>, detail: Vec<ErrorDetail>, complete: bool) -> ErrorBody {
        ErrorBody {
            exit,
            name: exit.name().to_string(),
            message: message.into(),
            detail,
            complete,
        }
    }

    /// A failure with one detail of code, at no loc, its message the failure's.
    pub fn one(exit: Exit, code: &str, message: impl Into<String>) -> ErrorBody {
        let message = message.into();
        ErrorBody::new(
            exit,
            message.clone(),
            vec![ErrorDetail::new(code, message, Vec::new())],
            true,
        )
    }

    /// The JSON the Python version prints for it (model_dump_json).
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).expect("an ErrorBody serializes")
    }
}

/// A folder or a file the system does not let the App read: in it may be all it held. Which of the two it is only its
/// reader knows: inside a folder that is closed too, the system does not say.
#[derive(Debug)]
pub struct Closed {
    path: PathBuf,
    what: &'static str,
    error: io::Error,
}

impl Closed {
    pub fn folder(path: &Path, error: io::Error) -> Closed {
        Closed {
            path: path.to_path_buf(),
            what: "文件夹",
            error,
        }
    }

    pub fn file(path: &Path, error: io::Error) -> Closed {
        Closed {
            path: path.to_path_buf(),
            what: "文件",
            error,
        }
    }

    /// Why, in the App's words where it has them.
    pub fn reason(&self) -> String {
        reason(&self.error)
    }
}

/// What the system does not let the App read, at loc.
pub fn closed(Closed { path, what, error }: Closed, loc: Vec<Loc>) -> ErrorBody {
    let (path, message) = (path.display(), format!("cannot read {}: {error}", path.display()));
    let reason = reason(&error);
    let (exit, code, hint) = match failure(error) {
        Why::NoAccess => {
            let hint = format!("没有权限打开 {path}，请检查这个{what}的权限");
            (Exit::Usage, "no_access", hint)
        }
        Why::InUse => {
            let hint = format!("{path} 正被别的程序打开，关掉那个程序后再试");
            (Exit::Locked, "file_in_use", hint)
        }
        _ => {
            let hint = format!("读不出 {path}（{reason}），请检查它所在的磁盘");
            (Exit::Usage, "hash_mismatch", hint)
        }
    };
    let detail = ErrorDetail {
        hint: Some(hint),
        ..ErrorDetail::new(code, message.clone(), loc)
    };
    match exit {
        Exit::Usage => usage(vec![detail], true),
        exit => ErrorBody::new(exit, message, vec![detail], true),
    }
}

/// A file that was not deleted; it is there as it was.
pub fn not_deleted(error: &NotWritten) -> ErrorBody {
    if !matches!(error.why, Why::NoAccess) {
        return not_written(error, Vec::new());
    }
    let path = error.path.display();
    let detail = ErrorDetail {
        hint: Some(format!("没有权限删除 {path}，请检查它所在文件夹的权限")),
        ..ErrorDetail::new("no_access", format!("no permission to delete {path}"), Vec::new())
    };
    usage(vec![detail], true)
}

/// A file that was not written, at loc. One in use is the Python version's own refusal (base.failure): LOCKED, at no
/// loc and in the code's general sentence; the others fail it (app_only::DIFFERENT_ANSWERS).
pub fn not_written(error: &NotWritten, loc: Vec<Loc>) -> ErrorBody {
    let path = error.path.display();
    let name = error.path.file_name().unwrap_or_default().display();
    let (exit, code, hint) = match &error.why {
        Why::InUse => return ErrorBody::one(Exit::Locked, "file_in_use", error.to_string()),
        Why::Other(_) => return ErrorBody::new(Exit::Internal, error.to_string(), Vec::new(), true),
        Why::IsFolder => {
            let hint = format!("{path} 是一个文件夹，请在后面加上文件名");
            (Exit::Usage, "exists", hint)
        }
        Why::Taken => {
            let hint = format!("{path} 已经有了，没有覆盖它；请再试一次");
            (Exit::Usage, "exists", hint)
        }
        Why::NoFolder => {
            let hint = format!("没法写入 {path}：它所在的文件夹不存在，也建不出来");
            (Exit::NotFound, "no_directory", hint)
        }
        Why::BadName => {
            let hint = format!("“{name}” 不能用作文件名：太长，或者含有系统不许用的字符。请换一个名称");
            (Exit::Usage, "bad_name", hint)
        }
        Why::NoAccess => {
            let hint = format!("没有权限写入 {path}，请检查这个文件夹的权限");
            (Exit::Usage, "no_access", hint)
        }
        Why::NoSpace => {
            let hint = format!("磁盘空间不够，写不下 {path}；请腾出一些空间再试");
            (Exit::Usage, "no_space", hint)
        }
    };
    let detail = ErrorDetail {
        hint: Some(hint),
        ..ErrorDetail::new(code, error.to_string(), loc)
    };
    match exit {
        Exit::Usage => usage(vec![detail], true),
        exit => ErrorBody::new(exit, error.to_string(), vec![detail], true),
    }
}

/// USAGE carrying details; the message is the first one's, located (details.usage).
pub fn usage(details: Vec<ErrorDetail>, complete: bool) -> ErrorBody {
    let first = details.first().expect("a usage failure has a detail");
    let more = if details.len() > 1 {
        format!(" (and {} more)", details.len() - 1)
    } else {
        String::new()
    };
    let at = first.loc.iter().map(ToString::to_string).collect::<Vec<_>>().join(".");
    let message = format!(
        "{}{}{more}",
        if at.is_empty() {
            String::new()
        } else {
            format!("{at}: ")
        },
        first.message
    );
    ErrorBody::new(Exit::Usage, message, details, complete)
}
