//! Bounded project sprint schedules (REQ-SPR-001 to REQ-SPR-003).

use crate::{days_between, is_date};

const MAX_SEGMENTS: usize = 128;
const MAX_NUMBER: i64 = i32::MAX as i64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SprintError {
    InvalidDate,
    InvalidNumber,
    InvalidCycle,
    InvalidMonths,
    InvalidHorizon,
    InvalidBoundary,
    TooManySegments,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Segment {
    start: String,
    number: u32,
    weeks: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SprintSegment {
    pub start_date: String,
    pub start_number: u32,
    pub cycle_weeks: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SprintSchedule {
    segments: Vec<Segment>,
    end: String,
}

fn valid_date(date: &str) -> bool {
    date.is_ascii() && is_date(date)
}

fn add_months(date: &str, months: u32) -> Result<String, SprintError> {
    if !valid_date(date) {
        return Err(SprintError::InvalidDate);
    }
    if !(1..=120).contains(&months) {
        return Err(SprintError::InvalidMonths);
    }
    let year: u32 = date[0..4].parse().map_err(|_| SprintError::InvalidDate)?;
    let month: u32 = date[5..7].parse().map_err(|_| SprintError::InvalidDate)?;
    let day: u32 = date[8..10].parse().map_err(|_| SprintError::InvalidDate)?;
    let target = year * 12 + month - 1 + months;
    let (year, month) = (target / 12, target % 12 + 1);
    if year > 9999 {
        return Err(SprintError::InvalidHorizon);
    }
    let leap = year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400));
    let max_day = match month {
        2 if leap => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    };
    Ok(format!("{year:04}-{month:02}-{:02}", day.min(max_day)))
}

fn check_cycle(weeks: u32) -> Result<(), SprintError> {
    if (1..=52).contains(&weeks) {
        Ok(())
    } else {
        Err(SprintError::InvalidCycle)
    }
}

impl SprintSchedule {
    pub fn from_segments(end: &str, segments: Vec<SprintSegment>) -> Result<Self, SprintError> {
        if !valid_date(end) {
            return Err(SprintError::InvalidDate);
        }
        if segments.is_empty() || segments.len() > MAX_SEGMENTS {
            return Err(SprintError::TooManySegments);
        }
        for (index, segment) in segments.iter().enumerate() {
            if !valid_date(&segment.start_date) {
                return Err(SprintError::InvalidDate);
            }
            check_cycle(segment.cycle_weeks)?;
            if segment.start_number == 0
                || i64::from(segment.start_number) > MAX_NUMBER
                || (index == 0 && segment.start_number > 1_000_000)
            {
                return Err(SprintError::InvalidNumber);
            }
            if segment.start_date.as_str() >= end {
                return Err(SprintError::InvalidHorizon);
            }
            if let Some(previous) = index.checked_sub(1).and_then(|i| segments.get(i)) {
                let elapsed = days_between(&previous.start_date, &segment.start_date)
                    .ok_or(SprintError::InvalidDate)?;
                let cycle = i64::from(previous.cycle_weeks) * 7;
                if elapsed <= 0 || elapsed % cycle != 0 {
                    return Err(SprintError::InvalidBoundary);
                }
                if i64::from(segment.start_number)
                    != i64::from(previous.start_number) + elapsed / cycle
                {
                    return Err(SprintError::InvalidNumber);
                }
            }
        }
        let schedule = Self {
            segments: segments
                .into_iter()
                .map(|s| Segment {
                    start: s.start_date,
                    number: s.start_number,
                    weeks: s.cycle_weeks,
                })
                .collect(),
            end: end.to_owned(),
        };
        schedule.check_numbers()?;
        Ok(schedule)
    }

    pub fn segments(&self) -> Vec<SprintSegment> {
        self.segments
            .iter()
            .map(|s| SprintSegment {
                start_date: s.start.clone(),
                start_number: s.number,
                cycle_weeks: s.weeks,
            })
            .collect()
    }

    pub fn create(start: &str, number: u32, weeks: u32, months: u32) -> Result<Self, SprintError> {
        if !(1..=1_000_000).contains(&number) {
            return Err(SprintError::InvalidNumber);
        }
        check_cycle(weeks)?;
        let end = add_months(start, months)?;
        let schedule = Self {
            segments: vec![Segment {
                start: start.to_owned(),
                number,
                weeks,
            }],
            end,
        };
        schedule.check_numbers()?;
        Ok(schedule)
    }

    pub fn end_exclusive(&self) -> &str {
        &self.end
    }

    pub fn sprint_number(&self, date: &str) -> Result<Option<u32>, SprintError> {
        if !valid_date(date) {
            return Err(SprintError::InvalidDate);
        }
        if date >= self.end.as_str() {
            return Ok(None);
        }
        let Some(segment) = self
            .segments
            .iter()
            .rev()
            .find(|s| s.start.as_str() <= date)
        else {
            return Ok(None);
        };
        let days = days_between(&segment.start, date).ok_or(SprintError::InvalidDate)?;
        let number = i64::from(segment.number) + days / (i64::from(segment.weeks) * 7);
        u32::try_from(number)
            .map(Some)
            .map_err(|_| SprintError::InvalidNumber)
    }

    pub fn extend(&mut self, end: &str) -> Result<(), SprintError> {
        if !valid_date(end) {
            return Err(SprintError::InvalidDate);
        }
        if end <= self.end.as_str() {
            return Err(SprintError::InvalidHorizon);
        }
        match add_months(&self.end, 120) {
            Ok(maximum) if end > maximum.as_str() => return Err(SprintError::InvalidHorizon),
            Err(SprintError::InvalidHorizon) | Ok(_) => {}
            Err(error) => return Err(error),
        }
        let mut candidate = self.clone();
        candidate.end = end.to_owned();
        candidate.check_numbers()?;
        *self = candidate;
        Ok(())
    }

    pub fn adjust(
        &mut self,
        start: &str,
        weeks: u32,
        months: u32,
        today: &str,
    ) -> Result<(), SprintError> {
        if !valid_date(start) || !valid_date(today) {
            return Err(SprintError::InvalidDate);
        }
        check_cycle(weeks)?;
        let end = add_months(start, months)?;
        if start <= today || start >= self.end.as_str() {
            return Err(SprintError::InvalidBoundary);
        }
        let segment = self
            .segments
            .iter()
            .rev()
            .find(|s| s.start.as_str() <= start)
            .ok_or(SprintError::InvalidBoundary)?;
        let elapsed = days_between(&segment.start, start).ok_or(SprintError::InvalidDate)?;
        if elapsed % (i64::from(segment.weeks) * 7) != 0 {
            return Err(SprintError::InvalidBoundary);
        }
        let number = self
            .sprint_number(start)?
            .ok_or(SprintError::InvalidBoundary)?;
        let mut candidate = self.clone();
        candidate.segments.retain(|s| s.start.as_str() < start);
        candidate.segments.push(Segment {
            start: start.to_owned(),
            number,
            weeks,
        });
        if candidate.segments.len() > MAX_SEGMENTS {
            return Err(SprintError::TooManySegments);
        }
        candidate.end = end;
        candidate.check_numbers()?;
        *self = candidate;
        Ok(())
    }

    fn check_numbers(&self) -> Result<(), SprintError> {
        for (index, segment) in self.segments.iter().enumerate() {
            let end = self
                .segments
                .get(index + 1)
                .map_or(self.end.as_str(), |next| next.start.as_str());
            let days = days_between(&segment.start, end).ok_or(SprintError::InvalidDate)?;
            let last = i64::from(segment.number) + (days - 1) / (i64::from(segment.weeks) * 7);
            if days <= 0 || last > MAX_NUMBER {
                return Err(SprintError::InvalidNumber);
            }
        }
        Ok(())
    }
}
