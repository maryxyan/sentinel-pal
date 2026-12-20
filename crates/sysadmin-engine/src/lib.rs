use sentinel_core_types::ContextKind;

pub const SENSITIVE_WINDOW_MESSAGE: &str = "Paused (Sensitive Window)";

pub fn is_blocked_window_title(window_title: &str, blocked_titles: &[String]) -> bool {
    let title = window_title.to_ascii_lowercase();
    blocked_titles.iter().any(|blocked| {
        let blocked = blocked.to_ascii_lowercase();
        !blocked.is_empty() && title.contains(&blocked)
    })
}

pub fn triage_prompt(kind: ContextKind) -> &'static str {
    match kind {
        ContextKind::TerminalSsh => "Return JSON for terminal triage. The diagnosis must be one sentence. Include 2-3 read-only verification commands as CopyCommand actions. Prefer commands such as dig, ss -tulpn, systemctl status, journalctl -u ... -n 50, exim -bp, csf -g, df -h, and PowerShell Test-NetConnection. Never recommend destructive or state-changing commands.",
        ContextKind::TicketOrChat => "Return JSON for ticket triage. The diagnosis must be a one-sentence issue summary. Include one read-only diagnostic check you should run first as a CopyCommand action, and one concise polite customer reply as a CopyReply action.",
        ContextKind::ConfigOrCode => "Return JSON for configuration/code triage. Give a one-sentence diagnosis and read-only verification actions only.",
        ContextKind::GeneralDesktop => "Return JSON for desktop triage. Give a concise one-sentence diagnosis and any safe read-only verification actions that are relevant.",
    }
}

pub fn classify(app_name: &str, window_title: &str) -> ContextKind {
    let app = app_name.to_ascii_lowercase();
    let title = window_title.to_ascii_lowercase();
    if [
        "windowsterminal", "wezterm-gui", "gnome-terminal-server",
        "putty", "kitty", "konsole",
    ].iter().any(|name| app.contains(name)) {
        return ContextKind::TerminalSsh;
    }
    if ["whmcs", "zendesk", "freshdesk", "tawk.to", "jira"]
        .iter().any(|name| title.contains(name)) {
        return ContextKind::TicketOrChat;
    }
    if app.contains("code") || app.contains("notepad") || app.contains("vim") {
        return ContextKind::ConfigOrCode;
    }
    ContextKind::GeneralDesktop
}

pub fn is_mutating_command(command: &str) -> bool {
    let lower = format!(" {} ", command.to_ascii_lowercase());
    [
        " rm ", " rm-", " mkfs", " dd ", " shutdown ", " reboot ",
        " iptables -f", " systemctl stop", " systemctl restart",
        " service stop", " service restart", " net stop ", " net start ",
    ].iter().any(|pattern| lower.contains(pattern))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identifies_terminal() {
        assert_eq!(classify("WindowsTerminal.exe", "server"), ContextKind::TerminalSsh);
    }

    #[test]
    fn flags_mutating_command() {
        assert!(is_mutating_command("sudo systemctl restart nginx"));
        assert!(!is_mutating_command("systemctl status nginx"));
    }

    #[test]
    fn terminal_prompt_is_safe() {
        assert!(triage_prompt(ContextKind::TerminalSsh).contains("read-only"));
    }

    #[test]
    fn blocks_sensitive_titles_case_insensitively() {
        let blocked = vec!["1password".into(), "KeePassXC".into()];
        assert!(is_blocked_window_title(
            "1Password — vault",
            &blocked
        ));
        assert!(!is_blocked_window_title("Terminal", &blocked));
    }
}
