use std::path::PathBuf;

/// 更新助手从命令行接收的参数（目录路径全部来自请求文件，而不是命令行）。
///
/// `Legacy` 仅用于兼容旧版本客户端通过 `--source/--target/--restart` 启动新助手的协议。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApplyMode {
    Signed {
        /// 一次性令牌，必须与请求文件中的令牌一致。
        token: String,
    },
    Legacy {
        source: PathBuf,
        target: PathBuf,
        restart: PathBuf,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApplyArgs {
    pub wait_pid: u32,
    pub mode: ApplyMode,
    pub restart_args: Vec<String>,
}

/// 解析 `--apply-update ...` 参数。
///
/// - 未出现 `--apply-update` 时返回 `None`（正常启动流程）；
/// - 出现但参数缺失、重复或非法时返回 `Some(Err(..))`，调用方必须报错退出，
///   而不是悄悄进入正常 UI 启动流程。
pub fn parse_apply_args(args: &[String]) -> Option<Result<ApplyArgs, String>> {
    if !args
        .iter()
        .any(|arg| arg.eq_ignore_ascii_case("--apply-update"))
    {
        return None;
    }

    let mut wait_pid: Option<u32> = None;
    let mut token: Option<String> = None;
    let mut legacy_source: Option<PathBuf> = None;
    let mut legacy_target: Option<PathBuf> = None;
    let mut legacy_restart: Option<PathBuf> = None;
    let mut restart_args = Vec::new();
    let mut index = 0;

    while index < args.len() {
        let arg = &args[index];
        let (flag, inline_value) = match arg.split_once('=') {
            Some((flag, value)) => (flag, Some(value.to_string())),
            None => (arg.as_str(), None),
        };
        let take_value = |index: &mut usize| -> Option<String> {
            if let Some(value) = inline_value.clone() {
                return Some(value);
            }
            *index += 1;
            args.get(*index).cloned()
        };

        if flag.eq_ignore_ascii_case("--apply-update") {
            if inline_value.is_some() {
                return Some(Err("--apply-update 不接受取值".to_string()));
            }
        } else if flag.eq_ignore_ascii_case("--wait-pid") {
            if wait_pid.is_some() {
                return Some(Err("--wait-pid 重复出现".to_string()));
            }
            let Some(value) = take_value(&mut index) else {
                return Some(Err("--wait-pid 缺少取值".to_string()));
            };
            match value.parse::<u32>() {
                Ok(parsed) => wait_pid = Some(parsed),
                Err(_) => {
                    return Some(Err(format!("--wait-pid 的取值无效：{value}")));
                }
            }
        } else if flag.eq_ignore_ascii_case("--token") {
            if token.is_some() {
                return Some(Err("--token 重复出现".to_string()));
            }
            match take_value(&mut index) {
                Some(value) if !value.is_empty() => token = Some(value),
                _ => return Some(Err("--token 缺少取值".to_string())),
            }
        } else if flag.eq_ignore_ascii_case("--restart-arg") {
            match take_value(&mut index) {
                Some(value) => restart_args.push(value),
                None => return Some(Err("--restart-arg 缺少取值".to_string())),
            }
        } else if flag.eq_ignore_ascii_case("--source") {
            if legacy_source.is_some() {
                return Some(Err("--source 重复出现".to_string()));
            }
            match take_value(&mut index) {
                Some(value) if !value.is_empty() => legacy_source = Some(PathBuf::from(value)),
                _ => return Some(Err("--source 缺少取值".to_string())),
            }
        } else if flag.eq_ignore_ascii_case("--target") {
            if legacy_target.is_some() {
                return Some(Err("--target 重复出现".to_string()));
            }
            match take_value(&mut index) {
                Some(value) if !value.is_empty() => legacy_target = Some(PathBuf::from(value)),
                _ => return Some(Err("--target 缺少取值".to_string())),
            }
        } else if flag.eq_ignore_ascii_case("--restart") {
            if legacy_restart.is_some() {
                return Some(Err("--restart 重复出现".to_string()));
            }
            match take_value(&mut index) {
                Some(value) if !value.is_empty() => legacy_restart = Some(PathBuf::from(value)),
                _ => return Some(Err("--restart 缺少取值".to_string())),
            }
        } else {
            return Some(Err(format!("未知的更新助手参数：{arg}")));
        }

        index += 1;
    }

    let mode = match (token, legacy_source, legacy_target, legacy_restart) {
        (Some(token), None, None, None) => ApplyMode::Signed { token },
        (None, Some(source), Some(target), Some(restart)) => {
            if wait_pid.is_none() {
                return Some(Err("旧协议参数缺少 --wait-pid".to_string()));
            }
            ApplyMode::Legacy {
                source,
                target,
                restart,
            }
        }
        (None, None, None, None) => return Some(Err("缺少 --token".to_string())),
        _ => return Some(Err("更新助手新旧协议参数不能混用或不完整".to_string())),
    };

    Some(Ok(ApplyArgs {
        wait_pid: wait_pid.unwrap_or(0),
        mode,
        restart_args,
    }))
}
