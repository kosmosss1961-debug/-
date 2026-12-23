use url::Url;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NavigationTarget {
    Url(String),
    Search(String),
}

pub fn classify_input(input: &str, search_template: &str) -> NavigationTarget {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return NavigationTarget::Search(String::new());
    }
    if let Some(url) = parse_url_like(trimmed) {
        return NavigationTarget::Url(url);
    }
    NavigationTarget::Search(build_search_url(trimmed, search_template))
}

pub fn parse_url_like(input: &str) -> Option<String> {
    let trimmed = input.trim();
    if trimmed.is_empty() || trimmed.contains(char::is_whitespace) {
        return None;
    }
    let candidate = if trimmed.contains("://") {
        trimmed.to_string()
    } else if trimmed.starts_with("localhost") || trimmed.starts_with("127.") || trimmed.starts_with("[::1]") {
        format!("http://{trimmed}")
    } else if looks_like_domain(trimmed) {
        format!("https://{trimmed}")
    } else {
        return None;
    };
    let parsed = Url::parse(&candidate).ok()?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return None;
    }
    if parsed.host_str().is_none_or(|h| h.is_empty()) {
        return None;
    }
    Some(parsed.to_string())
}

pub fn build_search_url(query: &str, template: &str) -> String {
    let encoded = url::form_urlencoded::byte_serialize(query.as_bytes()).collect::<String>();
    if template.contains("{q}") {
        template.replace("{q}", &encoded)
    } else if template.contains("%s") {
        template.replace("%s", &encoded)
    } else {
        format!("https://duckduckgo.com/?q={encoded}")
    }
}

pub fn host_of(url: &str) -> Option<String> {
    Url::parse(url).ok().and_then(|u| u.host_str().map(|s| s.to_ascii_lowercase()))
}

pub fn is_http_url(url: &str) -> bool {
    Url::parse(url).map(|u| matches!(u.scheme(), "http" | "https")).unwrap_or(false)
}

pub fn is_external_protocol(url: &str) -> bool {
    if let Ok(parsed) = Url::parse(url) {
        !matches!(parsed.scheme(), "http" | "https" | "about" | "data" | "blob")
    } else {
        false
    }
}

fn looks_like_domain(input: &str) -> bool {
    let host = input.split('/').next().unwrap_or("");
    let host = host.split(':').next().unwrap_or("");
    if host == "localhost" {
        return true;
    }
    if host.starts_with('[') && host.ends_with(']') {
        return true;
    }
    if host.chars().any(|c| !(c.is_ascii_alphanumeric() || c == '-' || c == '.' || c == '_')) {
        return false;
    }
    let labels: Vec<&str> = host.split('.').collect();
    if labels.len() < 2 {
        return false;
    }
    labels.iter().all(|label| !label.is_empty() && label.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn url_with_scheme_is_url() {
        assert_eq!(
            classify_input("https://example.com/a?b=1", "https://duckduckgo.com/?q={q}"),
            NavigationTarget::Url("https://example.com/a?b=1".to_string())
        );
    }

    #[test]
    fn bare_domain_becomes_https() {
        assert_eq!(
            classify_input("example.com/path", "https://duckduckgo.com/?q={q}"),
            NavigationTarget::Url("https://example.com/path".to_string())
        );
    }

    #[test]
    fn query_with_spaces_becomes_search() {
        assert_eq!(
            classify_input("как дела", "https://duckduckgo.com/?q={q}"),
            NavigationTarget::Search("https://duckduckgo.com/?q=%D0%BA%D0%B0%D0%BA+%D0%B4%D0%B5%D0%BB%D0%B0".to_string())
        );
    }

    #[test]
    fn yandex_and_google_templates_build_search() {
        let y = classify_input("погода москва", "https://yandex.ru/search/?text={q}");
        assert_eq!(
            y,
            NavigationTarget::Search(
                "https://yandex.ru/search/?text=%D0%BF%D0%BE%D0%B3%D0%BE%D0%B4%D0%B0+%D0%BC%D0%BE%D1%81%D0%BA%D0%B2%D0%B0".to_string()
            )
        );
        let g = classify_input("rustlang", "https://www.google.com/search?q={q}");
        assert_eq!(
            g,
            NavigationTarget::Search("https://www.google.com/search?q=rustlang".to_string())
        );
    }

    #[test]
    fn single_word_without_dot_is_search() {
        assert!(matches!(
            classify_input("стриж", "https://duckduckgo.com/?q={q}"),
            NavigationTarget::Search(_)
        ));
    }

    #[test]
    fn host_extraction_lowercases() {
        assert_eq!(host_of("https://EXAMPLE.com:443/x"), Some("example.com".to_string()));
    }
}
