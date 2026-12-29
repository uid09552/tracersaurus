//! The scenario tables of `docs/requirements/features/releases.feature`.

use super::*;
use crate::StageState;

const TODAY: &str = "2027-01-04";

/// "nothing", "released", "skipped", "planned DATE" or "rolledBack".
fn stage(name: &str, what: &str) -> ReleaseStage {
    let (state, planned_date, rolled_back) = match what.split_once(' ') {
        Some(("planned", date)) => (StageState::Planned, Some(date.to_owned()), false),
        _ => match what {
            "released" => (StageState::Released, None, false),
            "rolledBack" => (StageState::Released, None, true),
            "skipped" => (StageState::Skipped, None, false),
            _ => (StageState::NotPlanned, None, false),
        },
    };
    ReleaseStage {
        stage_id: format!("id-{name}"),
        stage_name: name.to_owned(),
        release_of_record: name == "prod",
        // "qa" and "prod" are mandatory, "dev" is optional.
        mandatory: name != "dev",
        state,
        planned_date,
        rolled_back,
    }
}

fn release(dev: &str, qa: &str, prod: &str) -> Vec<ReleaseStage> {
    vec![stage("dev", dev), stage("qa", qa), stage("prod", prod)]
}

/// REQ-REL-002: the status of a release.
#[test]
fn req_rel_002_the_status_of_a_release() {
    use ReleaseStatus::{Open, Overdue, Released};
    let cases = [
        ("released", "released", "planned 2027-01-08", Open),
        ("released", "released", "planned 2027-01-04", Open),
        ("released", "released", "planned 2027-01-03", Overdue),
        ("nothing", "released", "released", Released),
        ("skipped", "released", "released", Released),
        ("nothing", "nothing", "released", Open),
        ("released", "nothing", "nothing", Open),
        ("released", "released", "rolledBack", Open),
        // A stage still planned keeps a published release open.
        ("planned 2027-01-08", "released", "released", Open),
        ("planned 2027-01-01", "released", "released", Overdue),
    ];
    for (dev, qa, prod, want) in cases {
        let got = release_status(&release(dev, qa, prod), TODAY);
        assert_eq!(got, want, "{dev} / {qa} / {prod}");
    }
}

/// REQ-REL-002: without mandatory stages the release-of-record stage decides.
#[test]
fn req_rel_002_without_mandatory_stages_the_release_of_record_stage_decides() {
    let optional = |dev, prod| {
        let mut stages = release(dev, "nothing", prod);
        stages.iter_mut().for_each(|s| s.mandatory = false);
        release_status(&stages, TODAY)
    };
    assert_eq!(optional("released", "nothing"), ReleaseStatus::Open);
    assert_eq!(optional("nothing", "released"), ReleaseStatus::Released);
}

#[test]
fn req_rel_001_the_next_stage_is_the_earliest_planned_one() {
    let name = |stages: &[ReleaseStage]| next_stage(stages).map(|s| s.stage_name.clone());
    let later = release("released", "planned 2027-01-09", "planned 2027-01-08");
    assert_eq!(name(&later).as_deref(), Some("prod"));
    let tie = release("released", "planned 2027-01-08", "planned 2027-01-08");
    assert_eq!(name(&tie).as_deref(), Some("qa"));
    assert_eq!(name(&release("released", "skipped", "nothing")), None);
}

#[test]
fn req_rel_002_due_soon_is_today_to_six_days_ahead() {
    for (date, soon) in [
        ("2027-01-03", false),
        ("2027-01-04", true),
        ("2027-01-10", true),
        ("2027-01-11", false),
    ] {
        assert_eq!(is_due_soon(Some(date), TODAY), soon, "{date}");
    }
    assert!(!is_due_soon(None, TODAY));
}

/// REQ-REL-003: a dependency puts a release at risk.
#[test]
fn req_rel_003_a_dependency_puts_a_release_at_risk() {
    use LinkState::{AtRisk, Ready, Waiting};
    let consumer = [stage("prod", "planned 2027-01-08")];
    let cases = [
        ("released", Ready),
        ("skipped", Ready),
        ("planned 2027-01-04", Waiting),
        ("planned 2027-01-07", Waiting),
        ("planned 2027-01-08", Waiting),
        ("planned 2027-01-11", AtRisk),
        ("planned 2027-01-03", AtRisk),
        ("nothing", AtRisk),
        ("rolledBack", AtRisk),
    ];
    for (provider, want) in cases {
        let got = link_state(&consumer, &[stage("prod", provider)], false, TODAY);
        assert_eq!(got.map(|c| c.state), Some(want), "{provider}");
    }
}

/// REQ-REL-003: stages that do not count against a dependency.
#[test]
fn req_rel_003_stages_that_do_not_count_against_a_dependency() {
    let provider = release("nothing", "nothing", "released");
    for name in ["dev", "qa", "a stage the provider lacks"] {
        let mut planned = stage("qa", "planned 2027-01-08");
        planned.stage_id = format!("id-{name}");
        planned.stage_name = name.to_owned();
        for same_project in [true, false] {
            let got = link_state(
                std::slice::from_ref(&planned),
                &provider,
                same_project,
                TODAY,
            );
            assert_eq!(got.map(|c| c.state), Some(LinkState::Ready), "{name}");
        }
    }
    // Nothing recorded at an optional stage is fine without a later release.
    let consumer = [stage("dev", "planned 2027-01-08")];
    let got = link_state(&consumer, &[stage("dev", "nothing")], false, TODAY);
    assert_eq!(got.map(|c| c.state), Some(LinkState::Ready));
}

#[test]
fn req_rel_003_stages_of_one_project_match_by_id_others_by_name() {
    let mut consumer = stage("prod", "planned 2027-01-08");
    consumer.stage_name = "PROD".to_owned();
    let provider = [stage("prod", "nothing")];
    // Another project: the name, ignoring case.
    let got = link_state(std::slice::from_ref(&consumer), &provider, false, TODAY);
    assert_eq!(got.map(|c| c.state), Some(LinkState::AtRisk));
    // One project: the ID, whatever the name.
    consumer.stage_name = "live".to_owned();
    let got = link_state(std::slice::from_ref(&consumer), &provider, true, TODAY);
    assert_eq!(got.map(|c| c.state), Some(LinkState::AtRisk));
    consumer.stage_id = "other".to_owned();
    let got = link_state(&[consumer], &provider, true, TODAY);
    assert_eq!(got.map(|c| c.state), Some(LinkState::Ready));
}

#[test]
fn req_rel_003_without_a_planned_stage_there_is_no_state() {
    let consumer = release("released", "released", "nothing");
    assert_eq!(
        link_state(
            &consumer,
            &release("nothing", "nothing", "nothing"),
            true,
            TODAY
        ),
        None
    );
}

/// REQ-REL-003: the stage that is named, with the provider's date there.
#[test]
fn req_rel_003_the_stage_that_is_named() {
    let consumer = release("released", "planned 2027-01-06", "planned 2027-01-08");
    let provider = release("nothing", "planned 2027-01-05", "planned 2027-01-11");
    assert_eq!(
        link_state(&consumer, &provider, true, TODAY),
        Some(Comparison {
            state: LinkState::AtRisk,
            stage_name: "prod".to_owned(),
            planned_date: Some("2027-01-11".to_owned()),
        })
    );
    // Waiting names the first awaited stage, ready the first planned one.
    let provider = release("nothing", "released", "planned 2027-01-08");
    let got = link_state(&consumer, &provider, true, TODAY).map(|c| (c.state, c.stage_name));
    assert_eq!(got, Some((LinkState::Waiting, "prod".to_owned())));
    let provider = release("nothing", "released", "released");
    let got = link_state(&consumer, &provider, true, TODAY).map(|c| (c.state, c.stage_name));
    assert_eq!(got, Some((LinkState::Ready, "qa".to_owned())));
}
