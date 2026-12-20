use regex::Regex;

pub fn redact_secrets(input: &str) -> String {
    let mut output = input.to_string();
    let patterns = [
        (r"(?i)\b(Bearer)\s+[A-Za-z0-9._~+/=-]+", "${1} [REDACTED]"),
        (r"(?i)\b(MYSQL_PWD|PASS(?:WORD)?|API[_-]?KEY|TOKEN)\s*[=:]\s*[^\s,;]+", "${1}=[REDACTED]"),
        (r"(?s)-----BEGIN (?:RSA |EC |OPENSSH )?PRIVATE KEY-----.*?-----END (?:RSA |EC |OPENSSH )?PRIVATE KEY-----", "[REDACTED PRIVATE KEY]"),
    ];
    for (pattern, replacement) in patterns {
        output = Regex::new(pattern).expect("built-in redaction regex").replace_all(&output, replacement).into_owned();
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacts_password_assignment() {
        let redacted = redact_secrets("mysql --password=secret");
        assert!(redacted.contains("[REDACTED]"));
    }

    #[test]
    fn redacts_bearer_token() {
        let redacted = redact_secrets("Authorization: Bearer abc123");
        assert!(redacted.contains("Bearer [REDACTED]"));
    }
}
