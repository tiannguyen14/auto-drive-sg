//! Tách fileId / folderId (và resourcekey nếu có) từ các dạng link Google Drive.

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedLink {
    pub id: String,
    pub resource_key: Option<String>,
}

fn is_id(s: &str) -> bool {
    s.len() >= 10 && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

pub fn parse(input: &str) -> Option<ParsedLink> {
    let s = input.trim();
    if is_id(s) {
        return Some(ParsedLink { id: s.to_string(), resource_key: None });
    }
    let url = url::Url::parse(s).ok()?;
    let host = url.host_str().unwrap_or("");
    if !(host.ends_with("google.com") || host.ends_with("googleusercontent.com")) {
        return None;
    }
    let resource_key = url
        .query_pairs()
        .find(|(k, _)| k == "resourcekey")
        .map(|(_, v)| v.into_owned());

    // ?id=... (open?id=, uc?id=)
    if let Some((_, v)) = url.query_pairs().find(|(k, _)| k == "id") {
        if is_id(&v) {
            return Some(ParsedLink { id: v.into_owned(), resource_key });
        }
    }

    // /file/d/<id>, /document/d/<id>, /drive/folders/<id>, /drive/u/0/folders/<id>
    let segs: Vec<&str> = url.path_segments()?.collect();
    for w in segs.windows(2) {
        if (w[0] == "d" || w[0] == "folders") && is_id(w[1]) {
            return Some(ParsedLink { id: w[1].to_string(), resource_key });
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_common_links() {
        let id = "1AbCdEfGhIjKlMnOpQrStUvWxYz012345";
        for link in [
            format!("https://drive.google.com/file/d/{id}/view?usp=sharing"),
            format!("https://drive.google.com/drive/folders/{id}"),
            format!("https://drive.google.com/drive/u/1/folders/{id}?usp=drive_link"),
            format!("https://drive.google.com/open?id={id}"),
            format!("https://drive.google.com/uc?id={id}&export=download"),
            format!("https://docs.google.com/document/d/{id}/edit"),
            id.to_string(),
        ] {
            assert_eq!(parse(&link).unwrap().id, id, "{link}");
        }
        let p = parse(&format!("https://drive.google.com/drive/folders/{id}?resourcekey=0-abc")).unwrap();
        assert_eq!(p.resource_key.as_deref(), Some("0-abc"));
        assert!(parse("https://example.com/file/d/xxxxxxxxxxxxxxx").is_none());
    }
}
