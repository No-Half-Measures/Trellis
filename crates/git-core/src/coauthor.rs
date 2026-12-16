use std::collections::HashSet;

use serde::Serialize;

#[derive(Debug, Clone, Copy, Serialize, specta::Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum AiTool {
    Claude,
    Copilot,
    Codex,
    Gemini,
    Cursor,
    Aider,
    Devin,
    Jules,
}

#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct CoAuthor {
    pub name: String,
    pub email: String,
    pub tool: Option<AiTool>,
}

fn final_paragraph(message: &str) -> Option<(&str, &str)> {
    let lf = message.rfind("\n\n").map(|i| i + 2);
    let crlf = message.rfind("\r\n\r\n").map(|i| i + 4);
    Some(message.split_at(lf.max(crlf)?))
}

fn parse_line(line: &str) -> Option<(&str, &str)> {
    let (key, value) = line.split_once(':')?;
    if !key.eq_ignore_ascii_case("Co-authored-by") {
        return None;
    }
    let (name, email) = value.trim_end().strip_suffix('>')?.split_once('<')?;
    let name = name.trim();
    let (local, domain) = email.split_once('@')?;
    if name.is_empty()
        || name.contains('>')
        || local.is_empty()
        || domain.is_empty()
        || domain.contains('@')
        || email.contains(['<', '>'])
        || email.contains(char::is_whitespace)
    {
        return None;
    }
    Some((name, email))
}

pub(crate) fn strip_co_authors(body: &str) -> String {
    let body = body.trim_end();
    let (prefix, trailers) = final_paragraph(body).unwrap_or(("", body));
    let mut result = prefix.to_owned();
    for line in trailers.split_inclusive('\n') {
        if parse_line(line).is_none() {
            result.push_str(line);
        }
    }
    result.truncate(result.trim_end().len());
    result
}

pub(crate) fn co_authors(message: &str) -> Vec<CoAuthor> {
    let Some((_, trailers)) = final_paragraph(message.trim_end()) else {
        return Vec::new();
    };
    let mut seen = HashSet::new();
    let mut authors = Vec::new();
    for line in trailers.lines() {
        let Some((name, email)) = parse_line(line) else {
            continue;
        };
        if !seen.insert(email.to_ascii_lowercase()) {
            continue;
        }
        authors.push(CoAuthor {
            name: name.to_owned(),
            email: email.to_owned(),
            tool: detect(name, email),
        });
    }
    authors
}

fn detect(name: &str, email: &str) -> Option<AiTool> {
    let name = name.to_ascii_lowercase();
    let email = email.to_ascii_lowercase();
    let (local, domain) = email.split_once('@')?;
    Some(if email == "noreply@anthropic.com" {
        AiTool::Claude
    } else if email.contains("copilot") || matches!(name.as_str(), "copilot" | "github copilot") {
        AiTool::Copilot
    } else if email == "noreply@openai.com"
        || (domain == "users.noreply.github.com"
            && (local.contains("codex") || local.contains("chatgpt")))
        || name.starts_with("codex")
        || name.starts_with("chatgpt")
    {
        AiTool::Codex
    } else if name.starts_with("gemini") || local.contains("gemini") {
        AiTool::Gemini
    } else if email.ends_with("@cursor.com")
        || email.contains("cursoragent")
        || matches!(name.as_str(), "cursor" | "cursor agent")
    {
        AiTool::Cursor
    } else if email.ends_with("@aider.chat") || name.starts_with("aider") {
        AiTool::Aider
    } else if email.ends_with("@cognition.ai")
        || (name.starts_with("devin") && email.contains("devin"))
    {
        AiTool::Devin
    } else if email.contains("google-labs-jules") {
        AiTool::Jules
    } else {
        return None;
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_trailer_paragraph_including_duplicates() {
        let body = "Text  \n\nCo-authored-by: X <x@y>\nCO-AUTHORED-BY: X <x@y>\n";
        assert_eq!(strip_co_authors(body), "Text");
    }

    #[test]
    fn strips_trailer_only_body() {
        assert_eq!(strip_co_authors("Co-authored-by: X <x@y>"), "");
    }

    #[test]
    fn keeps_other_trailers_in_order() {
        let body = "Text\n\nSigned-off-by: A <a@b>\nCo-authored-by: X <x@y>\nReviewed-by: C <c@d>";
        assert_eq!(
            strip_co_authors(body),
            "Text\n\nSigned-off-by: A <a@b>\nReviewed-by: C <c@d>"
        );
    }

    #[test]
    fn keeps_co_authors_in_earlier_paragraphs() {
        let body = "Co-authored-by: X <x@y>\n\nText";
        assert_eq!(strip_co_authors(body), body);
    }

    #[test]
    fn keeps_malformed_co_authors() {
        let body = "Co-authored-by: nobody\nCo-authored-by: X <x@y>";
        assert_eq!(strip_co_authors(body), "Co-authored-by: nobody");
    }

    #[test]
    fn preserves_crlf() {
        let body = "Text\r\n\r\nCo-authored-by: X <x@y>\r\nSigned-off-by: A <a@b>\r\n";
        assert_eq!(strip_co_authors(body), "Text\r\n\r\nSigned-off-by: A <a@b>");
    }

    #[test]
    fn detects_tools_in_trailer_order() {
        let authors = co_authors(
            "Update tests\n\n\
            Co-Authored-By: Claude Opus 4.5 <noreply@anthropic.com>\n\
            Co-authored-by: Copilot <198982749+Copilot@users.noreply.github.com>\n\
            Co-authored-by: ChatGPT <noreply@openai.com>\n\
            Co-authored-by: Google Bot <GEMINI@google.com>\n\
            Co-authored-by: Cursor Agent <cursoragent@cursor.com>\n\
            Co-authored-by: aider (gpt-4o) <noreply@aider.chat>\n\
            Co-authored-by: Devin AI <devin[bot]@users.noreply.github.com>\n\
            Co-authored-by: Jules Bot <google-labs-jules[bot]@users.noreply.github.com>\n",
        );
        use AiTool::*;
        assert_eq!(
            authors.iter().map(|a| a.tool).collect::<Vec<_>>(),
            [Claude, Copilot, Codex, Gemini, Cursor, Aider, Devin, Jules].map(Some)
        );
    }

    #[test]
    fn detects_tool_identities() {
        use AiTool::*;
        for (name, email, tool) in [
            ("Bot", "NoReply@Anthropic.com", Claude),
            ("Bot", "NoReply@OpenAI.com", Codex),
            ("Bot", "123+codex[bot]@users.noreply.github.com", Codex),
            ("Bot", "123+chatgpt[bot]@users.noreply.github.com", Codex),
            ("Codex CLI", "bot@example.org", Codex),
            ("ChatGPT Agent", "bot@example.org", Codex),
            ("Gemini CLI", "bot@example.org", Gemini),
        ] {
            assert_eq!(detect(name, email), Some(tool), "{name} <{email}>");
        }
    }

    #[test]
    fn leaves_human_co_authors_unmarked() {
        for (name, email) in [
            ("Claude Monet", "claude@example.org"),
            ("Jules Verne", "jules@example.org"),
            ("Jules", "jules@example.org"),
            ("Sam", "sam@openai.com"),
            ("Alex", "alex@anthropic.com"),
            ("OpenAI Staff", "staff@example.org"),
            ("Lee", "lee@gemini.org"),
            ("Kim", "codex@example.org"),
        ] {
            assert_eq!(detect(name, email), None, "{name} <{email}>");
        }
    }

    #[test]
    fn keeps_first_valid_identity_in_final_paragraph() {
        let authors = co_authors(
            "Subject\r\n\r\nCo-authored-by: Claude <bot@anthropic.com>\r\n\r\n\
            Co-authored-by: Missing brackets\r\n\
            Co-authored-by: <missing@example.org>\r\n\
            Co-authored-by: Broken <bad>\r\n\
            CO-AUTHORED-BY: Devin Lee <Lee@example.org>\r\n\
            Co-authored-by: Alias <lee@EXAMPLE.org>\r\n\r\n",
        );
        assert_eq!(authors.len(), 1);
        assert_eq!(authors[0].name, "Devin Lee");
        assert_eq!(authors[0].email, "Lee@example.org");
        assert_eq!(authors[0].tool, None);
    }
}
