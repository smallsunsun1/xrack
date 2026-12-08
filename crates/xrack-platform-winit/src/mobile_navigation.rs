#[cfg(any(target_os = "android", target_os = "ios"))]
pub(crate) enum Target {
    Url(String),
    AppSettings,
    NotificationSettings,
}

#[cfg(any(target_os = "android", target_os = "ios"))]
pub(crate) struct Request {
    pub(crate) target: Target,
    pub(crate) reply: tokio::sync::oneshot::Sender<Result<bool, String>>,
}

pub(crate) fn absolute_external_url(input: &str) -> Result<String, String> {
    if input.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err("Encode whitespace and control characters in the URL.".into());
    }
    let url = url::Url::parse(input).map_err(|_| "Provide an absolute URL.")?;
    match url.scheme() {
        "file" | "content" | "intent" | "android-app" | "javascript" | "data" | "blob" => {
            Err("This URL scheme cannot be opened as an external link.".into())
        }
        _ => Ok(url.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::absolute_external_url;

    #[test]
    fn normalizes_web_and_app_links() {
        for (input, expected) in [
            ("HTTPS://example.org", "https://example.org/"),
            ("mailto:help@example.org", "mailto:help@example.org"),
            ("tel:+12025550123", "tel:+12025550123"),
            (
                "xrack-pocket://tasks?a=two%20words",
                "xrack-pocket://tasks?a=two%20words",
            ),
        ] {
            assert_eq!(absolute_external_url(input).as_deref(), Ok(expected));
        }
    }

    #[test]
    fn rejects_relative_and_non_launch_urls() {
        for input in [
            "../notes",
            "//example.org",
            "https://",
            "https://example.org/path with spaces",
            "https://example.org/\n",
            "FILE:///private/note.txt",
            "content://local/document",
            "intent://example.org",
            "javascript:void(0)",
        ] {
            assert!(absolute_external_url(input).is_err(), "{input:?}");
        }
    }
}
