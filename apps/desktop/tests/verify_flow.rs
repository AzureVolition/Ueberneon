//! Level 3 + SymPy: a wrong algebraic step must be caught before the proposal
//! reaches the user, and a right one must be recorded as *algebraically*
//! verified (not as a proof).

use std::sync::Arc;

use ueberneon_agent::deep::{
    ConceptDeepening, DerivationDraft, DerivationStep, Evidence, StepCheck,
};
use ueberneon_knowledge::{KnowledgeService, SqliteKnowledgeService};
use ueberneon_storage::Store;
use ueberneon_verify::{Check, DerivationVerdict, SympyVerifier, Verifier};

fn temp_dir() -> std::path::PathBuf {
    let p = std::env::temp_dir().join(format!("pkos-verify-{}", Store::next_id("t")));
    std::fs::create_dir_all(&p).unwrap();
    p
}

fn verifier(dir: &std::path::Path) -> Option<SympyVerifier> {
    let mut v = SympyVerifier::install(&dir.join("verify"), "python3").ok()?;
    v.probe().then_some(v)
}

fn derivation(left: &str, right: &str) -> DerivationDraft {
    DerivationDraft {
        premises: vec!["前提".into()],
        steps: vec![DerivationStep {
            statement: format!("{left} = {right}"),
            rule: Some("代数变形".into()),
            confidence: Some(0.9),
            check: Some(StepCheck::Equivalence {
                left: left.into(),
                right: right.into(),
            }),
        }],
        conclusion: "结论".into(),
    }
}

/// A wrong step must be caught. This is the whole point of the feature.
#[test]
fn a_wrong_algebraic_step_is_rejected() {
    let dir = temp_dir();
    let Some(mut v) = verifier(&dir) else {
        eprintln!("跳过：本机没有 sympy");
        return;
    };

    let bad = derivation("(a+b)**2", "a**2 + b**2");
    let verdict = v.verify(&Check::Equivalence {
        left: bad.steps[0]
            .check
            .as_ref()
            .map(|c| match c {
                StepCheck::Equivalence { left, .. } => left.clone(),
                _ => String::new(),
            })
            .unwrap(),
        right: match bad.steps[0].check.as_ref().unwrap() {
            StepCheck::Equivalence { right, .. } => right.clone(),
            _ => String::new(),
        },
    });
    assert!(verdict.is_rejected(), "{verdict:?}");
    assert_eq!(verdict.status_str(), "rejected");
    assert!(!verdict.detail.is_empty(), "must explain why");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_correct_step_is_verified_algebraically_not_proven() {
    let dir = temp_dir();
    let Some(mut v) = verifier(&dir) else {
        eprintln!("跳过：本机没有 sympy");
        return;
    };

    let good = derivation("(a+b)**2", "a**2 + 2*a*b + b**2");
    let (left, right) = match good.steps[0].check.as_ref().unwrap() {
        StepCheck::Equivalence { left, right } => (left.clone(), right.clone()),
        _ => unreachable!(),
    };
    let verdict = v.verify(&Check::Equivalence { left, right });
    assert!(verdict.is_verified(), "{verdict:?}");
    assert_eq!(
        verdict.status_str(),
        "verified_algebraic",
        "passing SymPy is not a proof"
    );
    assert!(
        verdict.verifier.starts_with("sympy "),
        "{}",
        verdict.verifier
    );

    // Aggregation over the derivation keeps the same honest wording.
    let steps = vec![(Some(Check::Identity { expr: "x-x".into() }), verdict)];
    let mut noop = ueberneon_verify::NoopVerifier;
    let total = ueberneon_verify::verify_steps(&steps, &mut noop);
    assert_eq!(total, DerivationVerdict::AllStepsVerified);
    assert_eq!(total.status_str(), "verified_algebraic");

    let _ = std::fs::remove_dir_all(&dir);
}

/// The verdict travels with the proposal into the database.
#[test]
fn verdict_is_persisted_with_the_derivation() {
    let dir = temp_dir();
    let ws = ueberneon_storage::filesystem::Workspace::open(&dir).unwrap();
    let store = Arc::new(Store::open(ws).unwrap());
    let knowledge = SqliteKnowledgeService::new(store.clone());

    let concept = knowledge.create_concept("特征值", None, None).unwrap();
    let page = knowledge
        .create_page_for_concept(&concept.id, "特征值")
        .unwrap();

    let deepening = ConceptDeepening {
        definition: Some("定义".into()),
        derivations: vec![derivation("(a+b)**2", "a**2+2*a*b+b**2")],
        ..Default::default()
    };
    let body = deepening.to_markdown(
        "特征值",
        &[Evidence {
            material_id: "m".into(),
            material_title: "线性代数".into(),
            page: 7,
            section: "第 1 章".into(),
            text: "…".into(),
        }],
    );

    let payload = serde_json::json!({
        "body": body,
        "derivations": [{
            "premises": ["前提"],
            "steps": [{"statement": "(a+b)^2 = a^2+2ab+b^2", "rule": "展开"}],
            "conclusion": "结论",
            "verification_status": "verified_algebraic",
            "verifier": "sympy 1.14.0",
        }],
    });
    let id = store
        .create_proposal(
            "deepen_concept",
            Some(&page.id),
            &payload,
            Some(page.version),
            "r",
        )
        .unwrap();
    let report = store.apply_proposal(&id).unwrap();
    assert_eq!(report.derivations_saved, 1);

    let rows: Vec<(String, Option<String>)> = store.with_conn(|conn| {
        let mut stmt = conn
            .prepare("SELECT verification_status, verifier FROM derivations WHERE concept_id = ?1")
            .unwrap();
        stmt.query_map([&concept.id], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .map(|r| r.unwrap())
            .collect()
    });
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].0, "verified_algebraic");
    assert_eq!(rows[0].1.as_deref(), Some("sympy 1.14.0"));

    let _ = std::fs::remove_dir_all(&dir);
}
