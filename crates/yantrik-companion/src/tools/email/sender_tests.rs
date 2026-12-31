//! Sending is authenticated by the service. No legacy token is needed for
//! the approval card or the local cache, even with a second account.
use super::*;
use serde_json::json;
use yantrik_companion_tools::fake_shell::{Answer, FakeShell, First};

fn account(name: &str, email: &str) -> EmailAccountConfig {
    // No refresh token: the old companion refresh fails without contacting a provider.
    serde_json::from_value(json!({
        "name": name, "email": email, "provider": "gmail", "auth_method": "oauth2",
        "oauth_token_expiry": 0, "oauth_access_token": "expired-fixture",
    }))
    .unwrap()
}

fn fixture() -> (yantrikdb_core::YantrikDB, ToolRegistry, i64) {
    let db = yantrikdb_core::YantrikDB::new(":memory:", 384).unwrap();
    let mut reg = ToolRegistry::new();
    register(
        &mut reg,
        vec![
            account("Home", "home@example.test"),
            account("Work", "work@example.test"),
        ],
    );
    let id = {
        let conn = db.conn();
        db::init_tables(&conn);
        let owner = db::ensure_account(&conn, "Work", "work@example.test", "gmail");
        db::upsert_email(
            &conn,
            owner,
            1,
            "INBOX",
            "from@example.test",
            "From",
            "work@example.test, copy@example.test",
            "Workshop",
            123.0,
            "Details",
            false,
            "<task@example.test>",
            "",
        )
    };
    (db, reg, id)
}

fn call(db: &yantrikdb_core::YantrikDB, reg: &ToolRegistry, name: &str, args: serde_json::Value) -> String {
    let _person = yantrik_companion_core::background_research::person_turn();
    let ctx = ToolContext {
        db,
        max_permission: PermissionLevel::Dangerous,
        registry_metadata: None,
        task_manager: None,
        incognito: true,
        agent_spawner: None,
    };
    reg.execute(&ctx, name, &args)
}

#[test]
fn all_four_sends_ask_with_the_selected_identity_without_refreshing_a_token() {
    let (db, reg, id) = fixture();
    for (name, args) in [
        (
            "email_send",
            json!({"account":"work", "to":"to@example.test", "subject":"Workshop", "body":"Hello"}),
        ),
        ("email_reply", json!({"id":id, "body":"Hello"})),
        ("email_reply_all", json!({"id":id, "body":"Hello"})),
        ("email_forward", json!({"id":id, "to":"to@example.test"})),
    ] {
        let shell = FakeShell::session(First::Pending, Answer::Denied);
        let said = call(&db, &reg, name, args);
        let cards = shell.cards();
        assert_eq!(cards.len(), 1, "{name}: {said}");
        assert_eq!(cards[0]["action"], "send_mail");
        let mail = &cards[0]["args_json"];
        assert_eq!(mail["account"], "work@example.test");
        assert!(!cards[0].to_string().contains("expired-fixture"));
        if name.starts_with("email_reply") {
            assert_eq!(mail["in_reply_to"], json!("<task@example.test>").to_string());
        }
        if name == "email_reply_all" {
            assert_eq!(mail["bcc"], json!("from@example.test, copy@example.test").to_string());
        }
        assert!(said.contains("said no"), "{name}: {said}");
        assert_eq!(shell.spent(), 0);
    }
}

#[test]
fn cache_reads_work_without_refreshing_a_token() {
    let (db, reg, _) = fixture();
    for (name, args) in [
        ("email_list", json!({"account":"1"})),
        (
            "email_search",
            json!({"account":"Work@example.test", "query":"Workshop"}),
        ),
    ] {
        let said = call(&db, &reg, name, args);
        assert!(said.contains("Workshop"), "{name}: {said}");
    }
}

#[test]
fn a_removed_sender_cannot_fall_back_to_another_account() {
    let (db, _, id) = fixture();
    let mut reg = ToolRegistry::new();
    register(&mut reg, vec![account("Home", "home@example.test")]);
    let shell = FakeShell::session(First::Pending, Answer::Denied);
    for name in ["email_reply", "email_reply_all", "email_forward"] {
        let said = call(
            &db,
            &reg,
            name,
            json!({"id":id, "body":"Hello", "to":"to@example.test"}),
        );
        assert!(said.contains("Account not found"), "{name}: {said}");
    }
    assert!(shell.cards().is_empty());
}
