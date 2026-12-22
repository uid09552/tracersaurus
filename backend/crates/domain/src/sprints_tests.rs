use crate::{SprintSchedule, SprintSegment};

#[test]
fn create_clips_and_extension_resumes_the_original_sprint() {
    let mut schedule = SprintSchedule::create("2027-01-06", 4, 3, 1).unwrap();
    assert_eq!(schedule.end_exclusive(), "2027-02-06");
    assert_eq!(schedule.sprint_number("2027-01-05").unwrap(), None);
    assert_eq!(schedule.sprint_number("2027-01-26").unwrap(), Some(4));
    assert_eq!(schedule.sprint_number("2027-01-27").unwrap(), Some(5));
    assert_eq!(schedule.sprint_number("2027-02-06").unwrap(), None);

    schedule.extend("2027-03-06").unwrap();
    assert_eq!(schedule.sprint_number("2027-02-06").unwrap(), Some(5));
    assert_eq!(schedule.sprint_number("2027-02-16").unwrap(), Some(5));
    assert_eq!(schedule.sprint_number("2027-02-17").unwrap(), Some(6));
}

#[test]
fn adjust_replaces_the_future_but_preserves_the_past() {
    let mut schedule = SprintSchedule::create("2027-01-06", 4, 3, 1).unwrap();
    schedule.adjust("2027-01-27", 2, 1, "2027-01-10").unwrap();
    assert_eq!(schedule.end_exclusive(), "2027-02-27");
    assert_eq!(schedule.sprint_number("2027-01-26").unwrap(), Some(4));
    assert_eq!(schedule.sprint_number("2027-01-27").unwrap(), Some(5));
    assert_eq!(schedule.sprint_number("2027-02-09").unwrap(), Some(5));
    assert_eq!(schedule.sprint_number("2027-02-10").unwrap(), Some(6));
    assert_eq!(schedule.sprint_number("2027-02-27").unwrap(), None);
}

#[test]
fn rejected_changes_leave_the_schedule_untouched() {
    let schedule = SprintSchedule::create("2027-01-06", 4, 3, 1).unwrap();
    for boundary in ["2027-01-06", "2027-01-10", "2027-01-20", "2027-02-06"] {
        let mut candidate = schedule.clone();
        assert!(candidate.adjust(boundary, 2, 1, "2027-01-10").is_err());
        assert_eq!(candidate, schedule);
    }
    let mut candidate = schedule.clone();
    assert!(candidate.extend("2027-02-06").is_err());
    assert_eq!(candidate, schedule);
    assert!(candidate.extend("2037-02-07").is_err());
    assert_eq!(candidate, schedule);
    assert!(candidate.sprint_number("not-a-date").is_err());
}

#[test]
fn an_earlier_adjustment_replaces_later_planned_segments() {
    let mut schedule = SprintSchedule::create("2027-01-06", 4, 3, 12).unwrap();
    schedule.adjust("2027-02-17", 2, 6, "2027-01-01").unwrap();
    schedule.adjust("2027-01-27", 1, 3, "2027-01-01").unwrap();
    assert_eq!(schedule.sprint_number("2027-02-17").unwrap(), Some(8));
    assert_eq!(schedule.sprint_number("2027-01-26").unwrap(), Some(4));
}

#[test]
fn persisted_segments_are_validated_before_they_are_used() {
    let segments = vec![
        SprintSegment {
            start_date: "2027-01-06".into(),
            start_number: 4,
            cycle_weeks: 3,
        },
        SprintSegment {
            start_date: "2027-01-27".into(),
            start_number: 5,
            cycle_weeks: 2,
        },
    ];
    let schedule = SprintSchedule::from_segments("2027-02-27", segments.clone()).unwrap();
    assert_eq!(schedule.sprint_number("2027-02-10").unwrap(), Some(6));
    assert_eq!(schedule.segments(), segments);

    let mut invalid = segments.clone();
    invalid[1].start_number = 6;
    assert!(SprintSchedule::from_segments("2027-02-27", invalid).is_err());
    let mut invalid = segments;
    invalid[1].start_date = "2027-01-20".into();
    assert!(SprintSchedule::from_segments("2027-02-27", invalid).is_err());
    assert!(SprintSchedule::from_segments("2027-02-27", vec![]).is_err());
}

#[test]
fn month_end_clamps_and_invalid_inputs_are_rejected() {
    assert_eq!(
        SprintSchedule::create("2027-01-31", 1, 1, 1)
            .unwrap()
            .end_exclusive(),
        "2027-02-28"
    );
    assert_eq!(
        SprintSchedule::create("2028-01-31", 1, 1, 1)
            .unwrap()
            .end_exclusive(),
        "2028-02-29"
    );
    for (date, number, weeks, months) in [
        ("2027-02-30", 1, 1, 1),
        ("9999-12-01", 1, 1, 1),
        ("2027-01-01", 0, 1, 1),
        ("2027-01-01", 1, 0, 1),
        ("2027-01-01", 1, 53, 1),
        ("2027-01-01", 1, 1, 0),
        ("2027-01-01", 1, 1, 121),
    ] {
        assert!(SprintSchedule::create(date, number, weeks, months).is_err());
    }
}
