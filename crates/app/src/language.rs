use clap::error::ErrorKind;
use serde_json::Value;
use wslctl_windows::i18n::{self, Language};

// Clap renders help and usage errors before returning the parsed command.
// Select the language before deriving it. Clap remains the argument validator.
pub fn select() {
    let mut args = std::env::args_os().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--" {
            break;
        }
        if arg == "--lang=zh-CN"
            || (arg == "--lang" && args.next().as_deref() == Some("zh-CN".as_ref()))
        {
            i18n::set_cli(Language::Chinese);
            break;
        }
    }
}

pub fn exit(error: clap::Error) -> ! {
    if i18n::cli() == Language::English {
        error.exit();
    }
    if error.use_stderr() {
        let reason = match error.kind() {
            ErrorKind::UnknownArgument => "未知参数",
            ErrorKind::InvalidSubcommand => "未知子命令",
            ErrorKind::MissingRequiredArgument => "缺少必填参数",
            ErrorKind::MissingSubcommand => "缺少子命令",
            ErrorKind::ArgumentConflict => "参数冲突",
            _ => "参数无效",
        };
        eprintln!("{reason}。请运行 wslctl-cli --lang zh-CN --help 查看用法。");
    } else {
        let help = error
            .to_string()
            .replace("Usage:", "用法：")
            .replace("Commands:", "子命令：")
            .replace("Arguments:", "参数：")
            .replace("Options:", "选项：")
            .replace("[OPTIONS]", "[选项]")
            .replace("<COMMAND>", "<子命令>")
            .replace(
                "Print this message or the help of the given subcommand(s)",
                "显示此帮助或指定子命令的帮助",
            )
            .replace("Print help", "显示帮助")
            .replace("Print version", "显示版本")
            .replace("possible values:", "可用值：")
            .replace("default:", "默认：");
        print!("{help}");
    }
    std::process::exit(error.exit_code())
}

// Only localize human-readable fields. Even if a user calls their distribution
// "已完成", the serialized name, path, registration and error code stay exact.
pub fn localize_messages(value: &mut Value) {
    if i18n::cli() == Language::Chinese {
        return;
    }
    match value {
        Value::Object(fields) => {
            // Only the catalog has display names. Instance names in other
            // commands are identifiers even when they equal a translated label.
            if fields.get("mode").and_then(Value::as_str) == Some("list") {
                if let Some(Value::Array(options)) = fields.get_mut("options") {
                    for item in options {
                        if let Some(Value::String(name)) = item.get_mut(1) {
                            *name = i18n::cli().render(name);
                        }
                    }
                }
                if let Some(Value::Array(software)) = fields.get_mut("software") {
                    for item in software {
                        if let Some(Value::String(name)) = item.get_mut("name") {
                            *name = i18n::cli().render(name);
                        }
                    }
                }
            }
            for (key, field) in fields {
                if matches!(
                    key.as_str(),
                    "error"
                        | "message"
                        | "label"
                        | "summary"
                        | "route"
                        | "note"
                        | "detail"
                        | "title"
                        | "description"
                        | "platformError"
                ) {
                    if let Value::String(s) = field {
                        *s = i18n::cli().render(s);
                    }
                } else if key == "notices"
                    && let Value::Array(notes) = field
                {
                    for note in notes {
                        if let Value::String(s) = note {
                            *s = i18n::cli().render(s);
                        }
                    }
                } else {
                    localize_messages(field);
                }
            }
        }
        Value::Array(items) => items.iter_mut().for_each(localize_messages),
        _ => {}
    }
}
