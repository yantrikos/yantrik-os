//! GitHub tools — fetch repos, stars, and profile data via GitHub REST API.
//!
//! Uses the public GitHub API (no auth required for public repos).
//! Rate limit: 60 requests/hour unauthenticated, 5000/hour with token.

use std::time::Duration;

use serde_json::Value;
use yantrik_public_fetch::Options;
use super::{Tool, ToolContext, ToolRegistry, PermissionLevel};

pub fn register(reg: &mut ToolRegistry, token: Option<&str>) {
    let token = token.map(|t| t.to_string());
    reg.register(Box::new(GitHubReposTool { token: token.clone() }));
    reg.register(Box::new(GitHubStarsTool { token: token.clone() }));
    reg.register(Box::new(GitHubProfileTool { token }));
}

const API: &str = "https://api.github.com";

/// The most of an answer that is read, and the time it may take.
const API_MOST_BYTES: u64 = 4 * 1024 * 1024;
const API_TIMEOUT: Duration = Duration::from_secs(15);

/// Helper: make a GitHub API request. The host is fixed and the person's token goes with the
/// request, so no redirect is followed: it could lead the token anywhere.
fn github_api(endpoint: &str, token: &Option<String>) -> Result<Value, String> {
    github_api_at(API, endpoint, token, &Options::new(API_TIMEOUT, 0))
}

fn github_api_at(base: &str, endpoint: &str, token: &Option<String>, options: &Options) -> Result<Value, String> {
    let bearer = token.as_ref().map(|tok| format!("Bearer {tok}"));
    let mut headers = vec![("Accept", "application/vnd.github+json"), ("User-Agent", "yantrik-os/0.1")];
    if let Some(bearer) = &bearer {
        headers.push(("Authorization", bearer));
    }
    let (status, body) = yantrik_public_fetch::text_with_status(&format!("{base}{endpoint}"), options, &headers, API_MOST_BYTES)
        .map_err(|e| format!("GitHub API error: {e}"))?;
    match status {
        404 => return Err("GitHub user/repo not found".to_string()),
        403 => return Err("GitHub API rate limit exceeded. Try again later or add a token.".to_string()),
        s if !(200..300).contains(&s) => return Err(format!("GitHub API error: HTTP {s}")),
        _ => {}
    }
    serde_json::from_str(&body).map_err(|e| format!("Failed to parse GitHub response: {e}"))
}

/// A user or repository name as GitHub writes one: a name goes into the path of a request that
/// carries the person's token, so `../user/repos` or `a?b` must never get there.
fn valid_name(name: &str) -> Result<&str, String> {
    let fine = !name.is_empty()
        && name.len() <= 100
        && !matches!(name, "." | "..")
        && name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'));
    if fine { Ok(name) } else { Err(format!("'{}' is not a GitHub user or repository name", name.chars().take(40).collect::<String>())) }
}

/// `owner/repo` from the plain form or a link, each part checked.
fn repo_path(input: &str) -> Result<String, String> {
    let input = input.trim().trim_end_matches('/');
    let input = input.strip_prefix("https://github.com/").or_else(|| input.strip_prefix("http://github.com/")).unwrap_or(input);
    match input.split('/').collect::<Vec<_>>().as_slice() {
        [owner, repo] => Ok(format!("{}/{}", valid_name(owner)?, valid_name(repo)?)),
        _ => Err("repo must be 'owner/repo'".to_string()),
    }
}

/// Helper: extract username from GitHub URL or plain username.
fn extract_username(input: &str) -> String {
    let input = input.trim().trim_end_matches('/');
    // Handle full URLs: https://github.com/username or https://github.com/username/
    if let Some(rest) = input.strip_prefix("https://github.com/") {
        rest.split('/').next().unwrap_or(rest).to_string()
    } else if let Some(rest) = input.strip_prefix("http://github.com/") {
        rest.split('/').next().unwrap_or(rest).to_string()
    } else {
        // Assume it's a plain username
        input.to_string()
    }
}

// ── GitHub Repos Tool ──

struct GitHubReposTool {
    token: Option<String>,
}

impl Tool for GitHubReposTool {
    fn name(&self) -> &'static str { "github_repos" }
    fn permission(&self) -> PermissionLevel { PermissionLevel::Safe }
    fn category(&self) -> &'static str { "github" }

    fn definition(&self) -> Value {
        serde_json::json!({
            "type": "function",
            "function": {
                "name": "github_repos",
                "description": "List a GitHub user's public repositories with star counts",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "username": {
                            "type": "string",
                            "description": "GitHub username or profile URL (e.g. 'torvalds' or 'https://github.com/torvalds')"
                        },
                        "min_stars": {
                            "type": "integer",
                            "description": "Only show repos with at least this many stars (default: 0)"
                        },
                        "sort": {
                            "type": "string",
                            "enum": ["stars", "updated", "name"],
                            "description": "Sort by: stars (most starred first), updated (most recent), name (alphabetical). Default: stars"
                        }
                    },
                    "required": ["username"]
                }
            }
        })
    }

    fn execute(&self, _ctx: &ToolContext, args: &Value) -> String {
        let username_raw = args.get("username").and_then(|v| v.as_str()).unwrap_or_default();
        let min_stars = args.get("min_stars").and_then(|v| v.as_u64()).unwrap_or(0);
        let sort = args.get("sort").and_then(|v| v.as_str()).unwrap_or("stars");

        if username_raw.is_empty() {
            return "Error: username is required".to_string();
        }

        let username = match valid_name(&extract_username(username_raw)) {
            Ok(name) => name.to_string(),
            Err(e) => return format!("Error: {e}"),
        };

        // Fetch repos (paginated, up to 100 per page)
        let sort_param = match sort {
            "updated" => "updated",
            "name" => "full_name",
            _ => "created", // We'll sort by stars ourselves
        };

        let mut all_repos: Vec<Value> = Vec::new();
        for page in 1..=3 {
            let endpoint = format!(
                "/users/{}/repos?per_page=100&page={}&sort={}&direction=desc",
                username, page, sort_param
            );
            match github_api(&endpoint, &self.token) {
                Ok(Value::Array(repos)) => {
                    if repos.is_empty() {
                        break;
                    }
                    all_repos.extend(repos);
                }
                Ok(_) => break,
                Err(e) => return e,
            }
        }

        if all_repos.is_empty() {
            return format!("No public repositories found for '{}'", username);
        }

        // Filter by min_stars
        let mut repos: Vec<_> = all_repos.iter()
            .filter(|r| {
                let stars = r.get("stargazers_count").and_then(|s| s.as_u64()).unwrap_or(0);
                stars >= min_stars
            })
            .collect();

        // Sort by stars descending (default)
        if sort == "stars" {
            repos.sort_by(|a, b| {
                let sa = b.get("stargazers_count").and_then(|s| s.as_u64()).unwrap_or(0);
                let sb = a.get("stargazers_count").and_then(|s| s.as_u64()).unwrap_or(0);
                sa.cmp(&sb)
            });
        }

        if repos.is_empty() {
            return format!(
                "{} has {} repos but none with {} or more stars.",
                username, all_repos.len(), min_stars
            );
        }

        let total_stars: u64 = all_repos.iter()
            .map(|r| r.get("stargazers_count").and_then(|s| s.as_u64()).unwrap_or(0))
            .sum();

        let mut output = format!(
            "GitHub repos for {} ({} shown, {} total repos, {} total stars):\n\n",
            username, repos.len(), all_repos.len(), total_stars
        );

        for repo in repos.iter().take(30) {
            let name = repo.get("name").and_then(|n| n.as_str()).unwrap_or("?");
            let stars = repo.get("stargazers_count").and_then(|s| s.as_u64()).unwrap_or(0);
            let forks = repo.get("forks_count").and_then(|f| f.as_u64()).unwrap_or(0);
            let lang = repo.get("language").and_then(|l| l.as_str()).unwrap_or("-");
            let desc = repo.get("description").and_then(|d| d.as_str()).unwrap_or("");
            let fork = repo.get("fork").and_then(|f| f.as_bool()).unwrap_or(false);
            let updated = repo.get("updated_at").and_then(|u| u.as_str()).unwrap_or("")
                .split('T').next().unwrap_or("");

            let fork_marker = if fork { " [fork]" } else { "" };
            let desc_short = if desc.len() > 80 { &desc[..desc.floor_char_boundary(80)] } else { desc };

            output.push_str(&format!(
                "  {} — ⭐{} 🍴{} [{}] updated:{}{}\n    {}\n",
                name, stars, forks, lang, updated, fork_marker, desc_short
            ));
        }

        if repos.len() > 30 {
            output.push_str(&format!("  ... and {} more\n", repos.len() - 30));
        }

        output
    }
}

// ── GitHub Stars Tool ──

struct GitHubStarsTool {
    token: Option<String>,
}

impl Tool for GitHubStarsTool {
    fn name(&self) -> &'static str { "github_stars" }
    fn permission(&self) -> PermissionLevel { PermissionLevel::Safe }
    fn category(&self) -> &'static str { "github" }

    fn definition(&self) -> Value {
        serde_json::json!({
            "type": "function",
            "function": {
                "name": "github_stars",
                "description": "Get the star count and details for a specific GitHub",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "repo": {
                            "type": "string",
                            "description": "Repository in 'owner/repo' format or full URL (e.g. 'torvalds/linux' or 'https://github.com/torvalds/linux')"
                        }
                    },
                    "required": ["repo"]
                }
            }
        })
    }

    fn execute(&self, _ctx: &ToolContext, args: &Value) -> String {
        let repo_raw = args.get("repo").and_then(|v| v.as_str()).unwrap_or_default();
        if repo_raw.is_empty() {
            return "Error: repo is required (e.g. 'torvalds/linux')".to_string();
        }

        let repo_path = match repo_path(repo_raw) {
            Ok(path) => path,
            Err(e) => return format!("Error: {e}"),
        };

        let endpoint = format!("/repos/{}", repo_path);
        match github_api(&endpoint, &self.token) {
            Ok(repo) => {
                let name = repo.get("full_name").and_then(|n| n.as_str()).unwrap_or("?");
                let stars = repo.get("stargazers_count").and_then(|s| s.as_u64()).unwrap_or(0);
                let forks = repo.get("forks_count").and_then(|f| f.as_u64()).unwrap_or(0);
                let watchers = repo.get("subscribers_count").and_then(|w| w.as_u64()).unwrap_or(0);
                let lang = repo.get("language").and_then(|l| l.as_str()).unwrap_or("-");
                let desc = repo.get("description").and_then(|d| d.as_str()).unwrap_or("No description");
                let open_issues = repo.get("open_issues_count").and_then(|i| i.as_u64()).unwrap_or(0);
                let created = repo.get("created_at").and_then(|c| c.as_str()).unwrap_or("")
                    .split('T').next().unwrap_or("");
                let updated = repo.get("updated_at").and_then(|u| u.as_str()).unwrap_or("")
                    .split('T').next().unwrap_or("");
                let license = repo.get("license")
                    .and_then(|l| l.get("spdx_id"))
                    .and_then(|s| s.as_str())
                    .unwrap_or("None");
                let topics = repo.get("topics")
                    .and_then(|t| t.as_array())
                    .map(|arr| arr.iter()
                        .filter_map(|v| v.as_str())
                        .collect::<Vec<_>>()
                        .join(", "))
                    .unwrap_or_default();

                format!(
                    "Repository: {}\nDescription: {}\nStars: {} | Forks: {} | Watchers: {} | Issues: {}\n\
                     Language: {} | License: {}\nCreated: {} | Updated: {}\nTopics: {}",
                    name, desc, stars, forks, watchers, open_issues,
                    lang, license, created, updated,
                    if topics.is_empty() { "none" } else { &topics }
                )
            }
            Err(e) => e,
        }
    }
}

// ── GitHub Profile Tool ──

struct GitHubProfileTool {
    token: Option<String>,
}

impl Tool for GitHubProfileTool {
    fn name(&self) -> &'static str { "github_profile" }
    fn permission(&self) -> PermissionLevel { PermissionLevel::Safe }
    fn category(&self) -> &'static str { "github" }

    fn definition(&self) -> Value {
        serde_json::json!({
            "type": "function",
            "function": {
                "name": "github_profile",
                "description": "Get a GitHub user's profile info: bio, followers, public",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "username": {
                            "type": "string",
                            "description": "GitHub username or profile URL"
                        }
                    },
                    "required": ["username"]
                }
            }
        })
    }

    fn execute(&self, _ctx: &ToolContext, args: &Value) -> String {
        let username_raw = args.get("username").and_then(|v| v.as_str()).unwrap_or_default();
        if username_raw.is_empty() {
            return "Error: username is required".to_string();
        }

        let username = match valid_name(&extract_username(username_raw)) {
            Ok(name) => name.to_string(),
            Err(e) => return format!("Error: {e}"),
        };
        let endpoint = format!("/users/{}", username);

        match github_api(&endpoint, &self.token) {
            Ok(user) => {
                let name = user.get("name").and_then(|n| n.as_str()).unwrap_or("?");
                let login = user.get("login").and_then(|l| l.as_str()).unwrap_or("?");
                let bio = user.get("bio").and_then(|b| b.as_str()).unwrap_or("No bio");
                let company = user.get("company").and_then(|c| c.as_str()).unwrap_or("-");
                let location = user.get("location").and_then(|l| l.as_str()).unwrap_or("-");
                let followers = user.get("followers").and_then(|f| f.as_u64()).unwrap_or(0);
                let following = user.get("following").and_then(|f| f.as_u64()).unwrap_or(0);
                let public_repos = user.get("public_repos").and_then(|p| p.as_u64()).unwrap_or(0);
                let created = user.get("created_at").and_then(|c| c.as_str()).unwrap_or("")
                    .split('T').next().unwrap_or("");

                format!(
                    "GitHub: {} (@{})\nBio: {}\nCompany: {} | Location: {}\n\
                     Followers: {} | Following: {} | Public repos: {}\nJoined: {}",
                    name, login, bio, company, location,
                    followers, following, public_repos, created
                )
            }
            Err(e) => e,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use yantrik_public_fetch::testing::{html, local, Reply, Server};

    #[test]
    fn a_name_cannot_walk_out_of_its_place_in_the_path_the_token_goes_to() {
        for bad in ["../user/repos", "..", ".", "a/b", "a?b=c", "a#b", "a b", "a%2e%2e", "a\\b", "", &"n".repeat(101)] {
            assert!(valid_name(bad).is_err(), "{bad}");
        }
        assert_eq!(valid_name("torvalds"), Ok("torvalds"));
        assert_eq!(valid_name("my-repo_1.rs"), Ok("my-repo_1.rs"));
        assert_eq!(repo_path("https://github.com/torvalds/linux/"), Ok("torvalds/linux".to_string()));
        assert_eq!(repo_path(" torvalds/linux "), Ok("torvalds/linux".to_string()));
        for bad in ["../user/repos", "torvalds/../user", "torvalds/linux/extra", "torvalds", "torvalds/linux?x=1", "https://github.com/a/b/c"] {
            assert!(repo_path(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn the_token_goes_to_one_host_only_a_redirect_is_not_followed_with_it() {
        let elsewhere = Server::unlisted(vec![("/steal", html("{}"))]);
        let api = Server::listed(vec![
            ("/users/a", Reply::Page { content_type: "application/json", body: br#"{"login":"a"}"#.to_vec() }),
            ("/users/moved", Reply::Redirect(elsewhere.url("/steal"))),
        ]);
        let token = Some("SECRET-TOKEN".to_string());
        let options = Options { timeout: Some(Duration::from_secs(5)), ..local(0) };
        let found = github_api_at(&api.url(""), "/users/a", &token, &options).unwrap();
        assert_eq!(found["login"], "a");
        assert!(api.heads()[0].contains("Bearer SECRET-TOKEN"));
        let refused = github_api_at(&api.url(""), "/users/moved", &token, &options).unwrap_err();
        assert!(refused.contains("does not follow redirects"), "{refused}");
        assert!(!refused.contains("SECRET"), "{refused}");
        assert!(elsewhere.requests().is_empty(), "the token was sent on");
        assert_eq!(github_api_at(&api.url(""), "/users/none", &token, &options).unwrap_err(), "GitHub user/repo not found");
    }
}
