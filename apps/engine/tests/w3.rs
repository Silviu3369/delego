//! W3 end to end through `ctl` on the fake server of every protocol family (M5 T5.5). For each
//! family: a fictional company's supplier offers and an invoice are added to the Library, a fake
//! provider speaking that family is added and its model qualified (the skill requires
//! `tool_calling`), and a task naming the agent Collator runs to the end. The acceptance is
//! checked by code through `ctl run check`: one JSON table whose every cell names a declared
//! column, is written as its column's type says and cites a passage the run read (the skill's
//! rubric), a context manifest for every model call, no tool operation above R2 and none outside
//! the skill, and the run's event chain intact. No family is named here (ADR-027).
#![cfg(windows)]

mod common;

use common::{Core, ctl, fresh_dir, submit, wait_for_run};
use delego_models::adapters::{FAMILIES, ToolNames};
use delego_models::fake_provider::{FakeProvider, FakeReply};
use delego_models::fake_scripts::{FAKE_MODEL, Script, render};
use delego_models::qualification::{IdealReply, Plan};
use serde_json::{Value, json};
use std::path::Path;
use std::sync::{Arc, mpsc};

const SKILL_TOOLS: [&str; 3] = ["workspace.search", "source.read", "artifact.write"];

/// A fictional company's documents (synthetic data only).
const OFFER_ACME: &str = "# Offer from Acme Parts to Northwind Tools\n\nAcme Parts offers steel brackets at 12.50 euro per unit.\n\nThis offer is valid until 31 December 2026.";
const OFFER_BOREL: &str = "# Borel Industrial, quotation for Northwind Tools\n\nUnit price for steel brackets: 11.80 euro.\n\nPrices valid until 15 January 2027.";
const INVOICE: &str = "# Invoice 2026-118 from Acme Parts\n\nNorthwind Tools bought 400 steel brackets in October 2026.\n\nTotal due: 5000.00 euro by 30 November 2026.";

/// A fake provider kept running on its own thread for the rest of the test process.
fn fake_provider(replies: Vec<FakeReply>) -> Arc<FakeProvider> {
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        let provider = Arc::new(
            runtime
                .block_on(FakeProvider::start(replies))
                .expect("start"),
        );
        sender.send(provider).expect("send");
        runtime.block_on(std::future::pending::<()>());
    });
    receiver.recv().expect("provider")
}

/// A model that answers every qualification call as written.
fn qualification(family: &str) -> Vec<FakeReply> {
    Plan::full()
        .calls()
        .iter()
        .enumerate()
        .map(|(n, call)| {
            let answer = match &call.ideal {
                IdealReply::Text(text) => Script::Text(text.clone()),
                IdealReply::ToolCall { name, arguments } => Script::ToolCall {
                    call_id: format!("call_q_{n}"),
                    wire_name: ToolNames::new([name.as_str()])
                        .expect("names")
                        .to_wire(name),
                    arguments: arguments.clone(),
                },
            };
            render(family, &answer, call.stream).expect("rendered")
        })
        .collect()
}

fn cell(column: &str, value: &str, source: &str, passage: u64) -> Value {
    json!({"column": column, "value": value, "source_id": source, "passage": passage})
}

/// The W3 turns of a model following the skill: search, read both offers, write the table,
/// answer. The invoice is found but holds no offer, so it gives no row.
fn w3(family: &str, acme: &str, borel: &str) -> Vec<FakeReply> {
    let names = ToolNames::new(SKILL_TOOLS).expect("names");
    let call = |id: &str, tool: &str, arguments: Value| Script::ToolCall {
        call_id: id.to_string(),
        wire_name: names.to_wire(tool),
        arguments,
    };
    let table = json!({
        "title": "Steel bracket offers",
        "question": "Compare the offers for steel brackets.",
        "columns": [
            {"name": "supplier", "type": "text", "description": "Who makes the offer."},
            {"name": "unit_price", "type": "number", "description": "Price of one bracket, in euro."},
            {"name": "valid_until", "type": "date", "description": "Last day the offer is valid."}
        ],
        "rows": [
            [cell("supplier", "Acme Parts", acme, 0), cell("unit_price", "12.50", acme, 1), cell("valid_until", "2026-12-31", acme, 2)],
            [cell("supplier", "Borel Industrial", borel, 0), cell("unit_price", "11.80", borel, 1), cell("valid_until", "2027-01-15", borel, 2)]
        ],
        "gaps": []
    });
    [
        call(
            "call_1",
            "workspace.search",
            json!({"query": "steel brackets offer unit price"}),
        ),
        call(
            "call_2",
            "source.read",
            json!({"source_id": acme, "start": 0}),
        ),
        call(
            "call_3",
            "source.read",
            json!({"source_id": borel, "start": 0}),
        ),
        call(
            "call_4",
            "artifact.write",
            json!({"path": "tables/steel-brackets.json", "media_type": "application/json",
                   "content": table.to_string()}),
        ),
        Script::Text("The table is at tables/steel-brackets.json.".to_string()),
    ]
    .iter()
    .map(|script| render(family, script, true).expect("rendered"))
    .collect()
}

fn ok(dir: &Path, args: &[&str]) -> Value {
    let (code, lines, stderr) = ctl(dir, args);
    assert_eq!(code, Some(0), "{args:?}: {stderr} {lines:?}");
    lines[0]["body"].clone()
}

fn add_document(dir: &Path, name: &str, text: &str) -> String {
    let file = dir.join(name);
    std::fs::write(&file, text).expect("document");
    ok(dir, &["document", "add", file.to_str().expect("path")])["source_id"]
        .as_str()
        .expect("id")
        .to_string()
}

/// The W3 acceptance, checked by code through `ctl run check`.
fn w3_acceptance(dir: &Path, run: &str) -> Vec<String> {
    let (code, lines, stderr) = ctl(dir, &["run", "check", run]);
    assert_eq!(lines[0]["kind"], "run.checked", "{stderr} {lines:?}");
    let body = &lines[0]["body"];
    assert_eq!(code, Some(if body["passed"] == true { 0 } else { 1 }));
    body["problems"]
        .as_array()
        .expect("problems")
        .iter()
        .map(|p| p.as_str().expect("text").to_string())
        .collect()
}

#[test]
fn w3_runs_end_to_end_through_ctl_on_every_protocol_family() {
    for (n, family) in FAMILIES.iter().enumerate() {
        let dir = fresh_dir("engine-w3", &format!("family-{n}"));
        let _core = Core::start(&dir);
        let acme = add_document(&dir, "offer-acme.md", OFFER_ACME);
        let borel = add_document(&dir, "offer-borel.md", OFFER_BOREL);
        add_document(&dir, "invoice-2026-118.md", INVOICE);

        let mut replies = qualification(family);
        replies.extend(w3(family, &acme, &borel));
        let provider = fake_provider(replies);
        let id = format!("fake-{n}");
        ok(
            &dir,
            &[
                "provider",
                "add",
                &id,
                "--protocol",
                family,
                "--base-url",
                &provider.base_url("/v1"),
                "--auth",
                "none",
                "--locality",
                "LOCAL",
            ],
        );
        ok(&dir, &["model", "enable", &id, FAKE_MODEL]);
        ok(&dir, &["model", "qualify", &id, FAKE_MODEL]);

        let task = json!({
            "goal": "Compare the offers for steel brackets: supplier, unit price and how long each offer is valid. Build a table.",
            "acceptance": {},
            "config": {
                "data_class": "INTERNAL",
                "budgets": {"model_calls": 16, "tool_calls": 30, "total_tokens": 400000, "max_output_tokens": 8000, "model_attempts": 2},
                "agent": {"id": "delego/collator"},
                "model": {"provider": id, "model": FAKE_MODEL},
                "system": [],
                "tools": [],
                "max_class": "R2"
            }
        });
        let run = submit(&dir, &task);
        let done = wait_for_run(&dir, &run, |body| {
            !["QUEUED", "ACTIVE"].contains(&body["status"].as_str().unwrap_or(""))
        });
        assert_eq!(done["status"], "SUCCEEDED", "{family}: {done}");
        assert_eq!(w3_acceptance(&dir, &run), Vec::<String>::new(), "{family}");

        // The run pinned Collator and its skill, with the skill's tools only.
        let shown = ok(&dir, &["run", "show", &run]);
        assert_eq!(
            shown["pinned"]["agent"]["id"], "delego/collator",
            "{family}"
        );
        assert_eq!(shown["pinned"]["skill"]["id"], "delego/extract-table");
        assert_eq!(shown["pinned"]["tools"], json!(SKILL_TOOLS));

        // What reached the provider: the skill's procedure and its tools, nothing else.
        let requests = provider.received();
        let last = requests.last().expect("a request").json().to_string();
        assert!(
            last.contains("Table from documents"),
            "{family}: the procedure was sent"
        );
        for other in ["inbox.read", "repository.publish"] {
            assert!(!last.contains(other), "{family}: {other} was not offered");
        }

        // The table is the run's artifact, as written.
        let artifacts = ok(&dir, &["artifact", "list"]);
        let table = artifacts["artifacts"]
            .as_array()
            .expect("artifacts")
            .iter()
            .find(|artifact| artifact["path"] == "tables/steel-brackets.json")
            .unwrap_or_else(|| panic!("{family}: no table in {artifacts}"));
        assert_eq!(table["media_type"], "application/json");
    }
}
