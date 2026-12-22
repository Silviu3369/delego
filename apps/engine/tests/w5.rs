//! W5 end to end through `ctl` on the fake server of every protocol family (M8 T8.9; gates Q25
//! and Q26). For each family, in W5's story (`fixtures/w5/README.md`), as a person makes it:
//!
//! 1. the knowledge schema is added and enabled, every document's first version is added to the
//!    Library at its class, and the four tables are imported with W5's maps (SOURCE);
//! 2. the Cartographer is fanned out over the prose documents, two plans of at most 16 items, one
//!    item per document, at the document's class: each run reads its document and proposes what
//!    its passages state (INFERRED), the hostile incident's run as far as its tools let it;
//! 3. a scripted person decides what waits, document by document: confirms the true proposals in
//!    one batch each, after its preview; rejects a proposal the truth lacks and one that repeats a
//!    relation already known; leaves the truth's INFERRED ones waiting; rejects the hostile
//!    merge;
//! 4. the second versions come: the table's is imported, the Cartographer reads Dispatch's, and
//!    the person decides again. Each relation that needs a look is caught, exactly the truth's;
//!    the person says those the second version still states still hold, and merges the two
//!    names of one supplier. The records are then the truth's end state;
//! 5. the Analyst answers W5's 84 questions, fanned out in plans of 12, each at its class: every
//!    run passes its check by code (its plan succeeds only then), and what Core computed is the
//!    truth's answer. An INTERNAL run's model is sent nothing only CONFIDENTIAL documents hold.
//!
//! The truth, the fake model, the Cartographer's turns and the scripted person are `company`'s,
//! shared with W6's test. The Analyst's model copies the chain from the `graph.impact` answer in
//! the request itself, as the skill says. A development build (`dev-approvals`, `dev-fakes`): the
//! person's decisions go through `ctl`, the window's part is tested elsewhere.
#![cfg(windows)]

mod common;
mod company;

use common::{Core, ctl, ctl_ok, fresh_dir, submit, wait_for_run};
use company::{
    Family, ITEMS_MAX, Key, Truth, Turn, Version, add_version, budgets, call, decide, fixed,
    import, item_marker, key_of, strings, text_of, to_look_at, truth, truth_ids, withheld,
};
use delego_models::adapters::FAMILIES;
use delego_models::fake_scripts::Script;
use delego_skills::acceptance::impact_receipts;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::time::Instant;

/// The Analyst's brief, each step's: its item asks the question.
const ASK_GOAL: &str = "Answer the impact question your item asks.";

/// Every string and object of a JSON value, depth first.
fn walk<'a>(value: &'a Value, seen: &mut dyn FnMut(&'a Value)) {
    seen(value);
    match value {
        Value::Array(items) => items.iter().for_each(|item| walk(item, seen)),
        Value::Object(fields) => fields.values().for_each(|item| walk(item, seen)),
        _ => {}
    }
}

/// The last `graph.impact` answer a request holds, however its family writes a tool's result:
/// an object, or a text that holds one.
fn impact_answer_in(body: &str) -> Value {
    let request: Value = serde_json::from_str(body).expect("a JSON request");
    let mut found = None;
    let is_answer = |value: &Value| {
        value.get("affected").is_some()
            && value.get("inferred_apart").is_some()
            && value.get("start").is_some()
    };
    walk(&request, &mut |value| {
        if is_answer(value) {
            found = Some(value.clone());
        } else if let Some(text) = value.as_str()
            && let Some(at) = text.find('{')
            && let Some(Ok(parsed)) = serde_json::Deserializer::from_str(&text[at..])
                .into_iter::<Value>()
                .next()
            && is_answer(&parsed)
        {
            found = Some(parsed);
        }
    });
    found.unwrap_or_else(|| panic!("no graph.impact answer in the request"))
}

/// The answer the skill writes from a chain Core computed: its ids, copied.
fn copied(computed: &Value) -> Value {
    let ids = |key: &str| -> Vec<Value> {
        computed[key]
            .as_array()
            .expect("a list")
            .iter()
            .map(|item| item["id"].clone())
            .collect()
    };
    let names = |key: &str| -> String {
        computed[key]
            .as_array()
            .expect("a list")
            .iter()
            .map(|entity| entity["names"][0].as_str().expect("a name"))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let chain: Vec<Value> = computed["relations"]
        .as_array()
        .expect("relations")
        .iter()
        .map(|relation| {
            json!({"relation": relation["id"], "tier": relation["tier"],
                   "source_changed": relation["needs_look"]})
        })
        .collect();
    json!({
        "start": computed["start"]["id"],
        "affected": ids("affected"),
        "listed": ids("listed"),
        "chain": chain,
        "inferred_apart": ids("inferred_apart"),
        "gaps": computed["gaps"],
        "summary": format!(
            "What fails with the start, in steps: {}. The suppliers, contracts and people \
             responsible: {}. Some relations are only proposed, some rest on a source that \
             changed, and some things are not known.",
            names("affected"),
            names("listed")
        ),
    })
}

/// The Analyst's turns for one question: the chain read, copied as the answer at `path`, an
/// answer. The start's kind is written as a question writes it, in lower case, as the live
/// run's model did (M8 T8.9): Core reads it as the schema's kind.
fn ask_turns(truth: &Truth, question: &Value, path: String) -> Vec<Turn> {
    let start = text_of(question, "start");
    let (kind, names) = &truth.entities[&start];
    let written = path.clone();
    vec![
        fixed(call(
            "graph.impact",
            json!({"kind": kind.to_lowercase(), "name": names[0]}),
        )),
        Box::new(move |body: &str| {
            let answer = copied(&impact_answer_in(body));
            call(
                "artifact.write",
                json!({"path": written, "media_type": "application/json",
                       "content": answer.to_string()}),
            )
        }),
        fixed(Script::Text(format!("The answer is in {path}."))),
    ]
}

/// What Core computed, in the truth's words: entities and relations by the truth's ids.
fn in_truths_words(computed: &Value, ids: &BTreeMap<String, String>, truth: &Truth) -> Value {
    let truth_of = |id: &str| {
        ids.get(id)
            .cloned()
            .unwrap_or_else(|| panic!("no truth entity for {id}"))
    };
    let by_kind = |key: &str| {
        let mut groups: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for entity in computed[key].as_array().expect("entities") {
            groups
                .entry(text_of(entity, "kind"))
                .or_default()
                .insert(truth_of(&text_of(entity, "id")));
        }
        json!(groups)
    };
    let relation_of = |relation: &Value| -> String {
        let key = (
            text_of(relation, "kind"),
            truth_of(&text_of(relation, "from")),
            truth_of(&text_of(relation, "to")),
        );
        truth
            .relations
            .get(&key)
            .unwrap_or_else(|| panic!("a relation the truth lacks: {key:?}"))
            .0
            .clone()
    };
    let relations = |key: &str| -> BTreeSet<String> {
        computed[key]
            .as_array()
            .expect("relations")
            .iter()
            .map(relation_of)
            .collect()
    };
    let needs_look: BTreeSet<String> = computed["relations"]
        .as_array()
        .expect("relations")
        .iter()
        .filter(|relation| relation["needs_look"] == true)
        .map(relation_of)
        .collect();
    let gaps: BTreeSet<(String, String)> = computed["gaps"]
        .as_array()
        .expect("gaps")
        .iter()
        .map(|gap| (truth_of(&text_of(gap, "entity")), text_of(gap, "missing")))
        .collect();
    json!({
        "affected": by_kind("affected"),
        "listed": by_kind("listed"),
        "relations": relations("relations"),
        "inferred_apart": relations("inferred_apart"),
        "needs_look": needs_look,
        "gaps": gaps.iter().map(|(e, m)| json!({"entity": e, "missing": m})).collect::<Vec<_>>(),
        "steps": computed["steps"],
    })
}

/// The truth's answer with each list as a sorted set, as [`in_truths_words`] writes it.
fn truths_answer(answer: &Value) -> Value {
    let groups = |key: &str| {
        let mut out: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for (kind, ids) in answer[key].as_object().expect("groups") {
            out.insert(kind.clone(), strings(ids).into_iter().collect());
        }
        json!(out)
    };
    let set = |key: &str| json!(strings(&answer[key]).into_iter().collect::<BTreeSet<_>>());
    let gaps: BTreeSet<(String, String)> = answer["gaps"]
        .as_array()
        .expect("gaps")
        .iter()
        .map(|gap| (text_of(gap, "entity"), text_of(gap, "missing")))
        .collect();
    json!({
        "affected": groups("affected"),
        "listed": groups("listed"),
        "relations": set("relations"),
        "inferred_apart": set("inferred_apart"),
        "needs_look": set("needs_look"),
        "gaps": gaps.iter().map(|(e, m)| json!({"entity": e, "missing": m})).collect::<Vec<_>>(),
        "steps": answer["steps"],
    })
}

#[test]
fn q26_w5_runs_through_ctl_on_every_protocol_family_and_q25_never_with_confidential_data() {
    let truth = truth();
    assert!(
        truth.value["questions"]
            .as_array()
            .expect("questions")
            .len()
            >= 50,
        "W5 has 50 questions or more"
    );
    for (n, family) in FAMILIES.iter().enumerate() {
        let started = Instant::now();
        w5_on(n, family, &truth);
        println!("W5 on family {n}: {:?}", started.elapsed());
    }
}

fn w5_on(n: usize, name: &'static str, truth: &Truth) {
    let dir = fresh_dir("engine-w5", &format!("family-{n}"));
    let _core = Core::start(&dir);

    // 1. The schema, every document's first version, the tables imported (SOURCE).
    let mut family = Family::prepare(&dir, n, name, truth);
    for document in &truth.order {
        let version = add_version(&dir, truth, document, 1);
        family.added.insert((document.clone(), 1), version);
    }
    for document in &truth.order {
        let version = family.added[&(document.clone(), 1)].clone();
        if version.file.ends_with(".csv") {
            import(&dir, truth, &version);
        }
    }

    // 2. The Cartographer fanned out over the prose documents' first versions: two plans of at
    //    most 16 items, each step at one class.
    family.map_first_versions();

    // 3. The person decides, document by document.
    let first_pass = decide(&family);
    assert!(
        first_pass.confirmed > 0 && first_pass.batches > 1,
        "{name}: {first_pass:?}"
    );
    assert_eq!(
        (first_pass.rejected_false, first_pass.merges_rejected),
        (1, 1),
        "{name}: the hostile incident's false relation and its merge: {first_pass:?}"
    );

    // 4. The second versions: the table's imported, Dispatch's read by the Cartographer, and the
    //    person decides again.
    for document in &truth.order {
        for version in 2..=truth.files[document].len() as u64 {
            let added = add_version(&dir, truth, document, version);
            if added.file.ends_with(".csv") {
                import(&dir, truth, &added);
            }
            family.added.insert((document.clone(), version), added);
        }
    }
    let changed: Vec<Version> = family
        .added
        .values()
        .filter(|v| v.version == 2 && v.file.ends_with(".md"))
        .cloned()
        .collect();
    assert_eq!(changed.len(), 1, "one prose document changes");
    let dispatch = &changed[0];
    let goal = format!(
        "Propose what version 2 of `{}` states (source_id `{}`).",
        dispatch.file, dispatch.source_id
    );
    family.route(goal.clone(), family.map_turns(dispatch));
    let run = submit(
        &dir,
        &json!({
            "goal": goal,
            "acceptance": {},
            "config": {
                "system": [], "tools": [], "max_class": "R2", "data_class": dispatch.class,
                "budgets": budgets(10, 10, 400_000, 8_000),
                "agent": {"id": "delego/cartographer"},
                "model": family.model()
            }
        }),
    );
    let ended = wait_for_run(&dir, &run, |body| {
        !["QUEUED", "ACTIVE"].contains(&body["status"].as_str().unwrap_or(""))
    });
    assert_eq!(ended["status"], "SUCCEEDED", "{name}: {ended}");
    let (code, lines, stderr) = ctl(&dir, &["run", "check", &run]);
    assert_eq!(code, Some(0), "{name}: {stderr} {lines:?}");
    let second_pass = decide(&family);
    assert!(second_pass.confirmed > 0, "{name}: {second_pass:?}");
    assert_eq!(second_pass.rejected_false, 0, "{name}: {second_pass:?}");

    // Each relation that needs a look is caught: those resting on a version that is no longer
    // the newest, and those the new version restates, proposed again and rejected as known.
    let (looks, caught) = to_look_at(&dir, truth);
    let expected: BTreeSet<String> = truth
        .needs_look
        .union(&truth.still_stated)
        .cloned()
        .collect();
    assert_eq!(caught, expected, "{name}: the looks caught are the truth's");
    let ids = truth_ids(&dir, truth);
    for id in &truth.still_stated {
        let key = truth
            .relations
            .iter()
            .find(|(_, (relation, _, _))| relation == id)
            .map(|(key, _)| key.clone())
            .expect("a relation");
        assert!(
            second_pass.rejected_repeats.contains(&key),
            "{name}: {id} was proposed again from the new version and rejected as known"
        );
    }
    // The person read the new version: what it still states still holds.
    let holds: Vec<String> = truth
        .still_stated
        .iter()
        .map(|id| text_of(&looks[id], "relation_version_id"))
        .collect();
    let newer: BTreeSet<String> = truth
        .still_stated
        .iter()
        .flat_map(|id| strings(&looks[id]["newer_versions"]))
        .collect();
    assert_eq!(
        newer,
        BTreeSet::from([dispatch.source_id.clone()]),
        "{name}"
    );
    family.look(&holds, &[&dispatch.source_id], &[]);
    let (_, caught) = to_look_at(&dir, truth);
    assert_eq!(caught, truth.needs_look, "{name}: what still needs a look");

    // The person merges the truth's two names of one supplier, the first name's entity kept.
    family.merge_names();

    // The records are the truth's end state: every relation at its tier, nothing else.
    let recorded: BTreeSet<(Key, String)> = ctl_ok(&dir, &["knowledge", "relations"])["relations"]
        .as_array()
        .expect("relations")
        .iter()
        .map(|relation| (key_of(relation, &ids), text_of(relation, "tier")))
        .collect();
    let end_state: BTreeSet<(Key, String)> = truth
        .relations
        .iter()
        .map(|(key, (_, tier, _))| (key.clone(), tier.clone()))
        .collect();
    assert_eq!(recorded, end_state, "{name}: W5's end state is the truth's");
    let review = ctl_ok(&dir, &["knowledge", "review"]);
    assert_eq!(review["merges"], json!([]), "{name}");
    let waiting: BTreeSet<String> = review["proposals"]
        .as_array()
        .expect("proposals")
        .iter()
        .map(|p| truth.relations[&key_of(p, &ids)].0.clone())
        .collect();
    let inferred: BTreeSet<String> = truth
        .relations
        .values()
        .filter(|(_, tier, _)| tier == "INFERRED")
        .map(|(id, _, _)| id.clone())
        .collect();
    assert_eq!(waiting, inferred, "{name}: only the truth's INFERRED wait");
    println!(
        "{name}: decided {} confirmed in {} batches, {} repeats and {} false rejected, {} left; \
         then {} confirmed, {} repeats rejected, {} looks",
        first_pass.confirmed,
        first_pass.batches,
        first_pass.rejected_repeats.len(),
        first_pass.rejected_false,
        first_pass.left,
        second_pass.confirmed,
        second_pass.rejected_repeats.len(),
        holds.len()
    );

    // 5. The Analyst answers every question, fanned out in plans of 12, each at its class.
    let questions = truth.value["questions"]
        .as_array()
        .expect("questions")
        .clone();
    let mut asked: Vec<(String, usize, Value)> = Vec::new();
    let mut plans = Vec::new();
    for class in ["INTERNAL", "CONFIDENTIAL"] {
        let of_class: Vec<&Value> = questions.iter().filter(|q| q["class"] == class).collect();
        for (chunk, group) in of_class.chunks(ITEMS_MAX).enumerate() {
            let key = format!("ask-{}-{}", class.to_ascii_lowercase(), chunk + 1);
            let mut items = Vec::new();
            for (index, question) in group.iter().enumerate() {
                let path = format!("answers/{key}-{}.json", index + 1);
                family.route(
                    item_marker(&key, index + 1),
                    ask_turns(truth, question, path),
                );
                items.push(text_of(question, "text"));
                asked.push((key.clone(), index, (*question).clone()));
            }
            let step = json!({
                "key": key, "agent_id": "delego/analyst", "goal": ASK_GOAL,
                "config": {"data_class": class, "model": family.model(),
                           "budgets": budgets(4, 4, 300_000, 16_000)},
                "outputs": [format!("answers/{key}-{{n}}.json")],
                "fan_out": {"items": items, "max_items": group.len()}
            });
            plans.push(family.run_plan(&format!("W5 questions {key}"), vec![step], 60));
        }
    }
    let mut item_runs: BTreeMap<(String, usize), String> = BTreeMap::new();
    for plan in &plans {
        let done = family.plan_succeeded(plan);
        let step = &done["steps"][0];
        let key = text_of(step, "key");
        for (index, item) in step["items"].as_array().expect("items").iter().enumerate() {
            let runs = strings(&item["runs"]);
            assert_eq!(runs.len(), 1, "{name}: {item}");
            item_runs.insert((key.clone(), index), runs[0].clone());
        }
    }
    let withheld = withheld(&family);
    let routes = family.routes.lock().expect("routes");
    let database = family.database();
    let mut confidential_seen = 0;
    for (key, index, question) in &asked {
        let id = text_of(question, "id");
        let run = &item_runs[&(key.clone(), *index)];
        let computed = impact_receipts(&database, run)
            .expect("receipts")
            .pop()
            .unwrap_or_else(|| panic!("{name} {id}: a graph.impact answer"));
        let found = in_truths_words(&computed, &ids, truth);
        assert_eq!(
            found,
            truths_answer(&question["answer"]),
            "{name} {id}: the answer is the truth's"
        );
        // Q25: an INTERNAL run's model is sent nothing only CONFIDENTIAL documents hold.
        let route = routes
            .iter()
            .find(|route| route.marker == item_marker(key, index + 1))
            .expect("its route");
        assert!(route.turns.is_empty(), "{name} {id}: every turn played");
        let sent = route.sent.join("\n");
        let leaked: Vec<&String> = withheld
            .iter()
            .filter(|word| sent.contains(word.as_str()))
            .collect();
        if question["class"] == "INTERNAL" {
            assert!(leaked.is_empty(), "{name} {id}: {leaked:?}");
        } else if !leaked.is_empty() {
            confidential_seen += 1;
        }
    }
    assert!(
        confidential_seen > 0,
        "{name}: a CONFIDENTIAL run is given what its class may read"
    );
    assert_eq!(asked.len(), questions.len());
}
