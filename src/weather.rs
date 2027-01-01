use serde::Deserialize;

const OPEN_METEO_URL: &str = "https://api.open-meteo.com/v1/forecast";
const CM_PER_INCH: f64 = 2.54;
const FORECAST_DAYS: &str = "3";
const POW_FORECAST_DAYS: &str = "8"; // index 0 = today, indices 1..=7 = next 7 days
const MIN_POW_CM: f64 = CM_PER_INCH; // strictly greater than 1.0 in

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PowWindow {
    Tomorrow,
    ThreeDays,
    FiveDays,
    SevenDays,
}

impl PowWindow {
    pub fn from_option(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "tomorrow" => Some(Self::Tomorrow),
            "3d" => Some(Self::ThreeDays),
            "5d" => Some(Self::FiveDays),
            "7d" => Some(Self::SevenDays),
            _ => None,
        }
    }

    pub fn days(self) -> usize {
        match self {
            Self::Tomorrow => 1,
            Self::ThreeDays => 3,
            Self::FiveDays => 5,
            Self::SevenDays => 7,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Tomorrow => "Tomorrow",
            Self::ThreeDays => "Next 3 days",
            Self::FiveDays => "Next 5 days",
            Self::SevenDays => "Next week",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct PowDayEntry {
    pub mountain_name: &'static str,
    pub date: String,
    pub day_cm: f64,
    pub prior_cm: f64,
    pub score_cm: f64,
}

#[derive(Debug, Clone, Copy)]
pub struct Mountain {
    pub name: &'static str,
    pub slug: &'static str,
    pub lat: f64,
    pub lon: f64,
}

pub const MOUNTAINS: &[Mountain] = &[
    Mountain {
        name: "Okemo",
        slug: "okemo",
        lat: 43.4014,
        lon: -72.7167,
    },
    Mountain {
        name: "Stowe",
        slug: "stowe",
        lat: 44.5303,
        lon: -72.7814,
    },
    Mountain {
        name: "Crotched",
        slug: "crotched",
        lat: 43.0023,
        lon: -71.8786,
    },
    Mountain {
        name: "Sunapee",
        slug: "sunapee",
        lat: 43.3082,
        lon: -72.0712,
    },
    Mountain {
        name: "Mount Snow",
        slug: "mount-snow",
        lat: 42.9589,
        lon: -72.9237,
    },
    Mountain {
        name: "Attitash",
        slug: "attitash",
        lat: 44.0822,
        lon: -71.2297,
    },
    Mountain {
        name: "Wildcat",
        slug: "wildcat",
        lat: 44.2631,
        lon: -71.2383,
    },
    Mountain {
        name: "Hunter",
        slug: "hunter",
        lat: 42.2048,
        lon: -74.2099,
    },
];

#[derive(Debug)]
pub enum WeatherError {
    RequestFailed,
    InvalidResponse,
}

#[derive(Debug, Deserialize)]
pub struct OpenMeteoResponse {
    pub daily: DailyForecast,
}

#[derive(Debug, Deserialize)]
pub struct DailyForecast {
    pub time: Vec<String>,
    pub snowfall_sum: Vec<Option<f64>>,
}

pub fn find_mountain(input: &str) -> Option<&'static Mountain> {
    let normalized = input.trim().to_ascii_lowercase();
    MOUNTAINS
        .iter()
        .find(|m| m.slug == normalized || m.name.to_ascii_lowercase() == normalized)
}

pub fn supported_mountain_names() -> String {
    let mut names = Vec::with_capacity(MOUNTAINS.len());
    for m in MOUNTAINS {
        names.push(m.name);
    }
    names.join(", ")
}

pub fn cm_to_inches(cm: f64) -> f64 {
    cm / CM_PER_INCH
}

pub fn format_mountain_forecast(mountain_name: &str, forecast: &OpenMeteoResponse) -> String {
    let mut lines = vec![format!("**{mountain_name} — 3-day snowfall forecast:**")];
    let mut total_cm = 0.0;

    for (date, maybe_cm) in forecast.daily.time.iter().zip(&forecast.daily.snowfall_sum) {
        let cm = maybe_cm.unwrap_or(0.0);
        total_cm += cm;
        lines.push(format!("- {date}: {:.1} in", cm_to_inches(cm)));
    }

    lines.push(format!("**Total:** {:.1} in", cm_to_inches(total_cm)));
    lines.join("\n")
}

pub fn format_all_mountains_summary(forecasts: &[(&Mountain, &OpenMeteoResponse)]) -> String {
    let mut lines = vec!["**Epic Northeast — 3-day snowfall totals:**".to_string()];

    for (mountain, forecast) in forecasts {
        let mut total_cm = 0.0;
        for maybe_cm in &forecast.daily.snowfall_sum {
            total_cm += maybe_cm.unwrap_or(0.0);
        }
        lines.push(format!(
            "- {}: {:.1} in",
            mountain.name,
            cm_to_inches(total_cm)
        ));
    }

    lines.join("\n")
}

pub async fn fetch_mountain_snowfall(
    client: &reqwest::Client,
    mountain: &Mountain,
) -> Result<String, WeatherError> {
    let lat = mountain.lat.to_string();
    let lon = mountain.lon.to_string();

    let response = client
        .get(OPEN_METEO_URL)
        .query(&[
            ("latitude", lat.as_str()),
            ("longitude", lon.as_str()),
            ("daily", "snowfall_sum"),
            ("timezone", "America/New_York"),
            ("forecast_days", FORECAST_DAYS),
        ])
        .send()
        .await
        .map_err(|_| WeatherError::RequestFailed)?
        .error_for_status()
        .map_err(|_| WeatherError::RequestFailed)?;

    let parsed: OpenMeteoResponse = response
        .json()
        .await
        .map_err(|_| WeatherError::InvalidResponse)?;

    Ok(format_mountain_forecast(mountain.name, &parsed))
}

/// Fetches all Epic Northeast mountains in a single Open-Meteo request so we stay
/// well within Discord's 3-second interaction deadline.
pub async fn fetch_all_snowfall(client: &reqwest::Client) -> Result<String, WeatherError> {
    let lats = MOUNTAINS
        .iter()
        .map(|m| m.lat.to_string())
        .collect::<Vec<String>>()
        .join(",");
    let lons = MOUNTAINS
        .iter()
        .map(|m| m.lon.to_string())
        .collect::<Vec<String>>()
        .join(",");

    let response = client
        .get(OPEN_METEO_URL)
        .query(&[
            ("latitude", lats.as_str()),
            ("longitude", lons.as_str()),
            ("daily", "snowfall_sum"),
            ("timezone", "America/New_York"),
            ("forecast_days", FORECAST_DAYS),
        ])
        .send()
        .await
        .map_err(|_| WeatherError::RequestFailed)?
        .error_for_status()
        .map_err(|_| WeatherError::RequestFailed)?;

    let parsed: Vec<OpenMeteoResponse> = response
        .json()
        .await
        .map_err(|_| WeatherError::InvalidResponse)?;

    if parsed.len() != MOUNTAINS.len() {
        return Err(WeatherError::InvalidResponse);
    }

    let pairs: Vec<(&Mountain, &OpenMeteoResponse)> = MOUNTAINS.iter().zip(parsed.iter()).collect();
    Ok(format_all_mountains_summary(&pairs))
}

/// For each mountain, picks the single best candidate day in `1..=window.days()`
/// scored as `day_cm + prior_day_cm`. Ties prefer the earlier date.
/// Returns all mountains sorted by score descending, then date ascending, then name ascending.
pub fn rank_pow_days(
    forecasts: &[(&Mountain, &OpenMeteoResponse)],
    window: PowWindow,
) -> Vec<PowDayEntry> {
    let mut best_entries = Vec::with_capacity(forecasts.len());

    for (mountain, forecast) in forecasts {
        let len = forecast
            .daily
            .time
            .len()
            .min(forecast.daily.snowfall_sum.len());
        let last_idx = window.days().min(len.saturating_sub(1));

        let mut best: Option<PowDayEntry> = None;
        for i in 1..=last_idx {
            let prior_cm = forecast.daily.snowfall_sum[i - 1].unwrap_or(0.0);
            let day_cm = forecast.daily.snowfall_sum[i].unwrap_or(0.0);
            let score_cm = prior_cm + day_cm;

            let is_better = match &best {
                None => true,
                // Strict `>` keeps the earlier date when scores tie.
                Some(current) => score_cm > current.score_cm,
            };

            if is_better {
                best = Some(PowDayEntry {
                    mountain_name: mountain.name,
                    date: forecast.daily.time[i].clone(),
                    day_cm,
                    prior_cm,
                    score_cm,
                });
            }
        }

        if let Some(entry) = best {
            best_entries.push(entry);
        }
    }

    best_entries.sort_by(|a, b| {
        b.score_cm
            .total_cmp(&a.score_cm)
            .then_with(|| a.date.cmp(&b.date))
            .then_with(|| a.mountain_name.cmp(b.mountain_name))
    });

    best_entries
}

pub fn format_pow_days(entries: &[PowDayEntry], window: PowWindow) -> String {
    let qualifying: Vec<&PowDayEntry> = entries
        .iter()
        .filter(|entry| entry.score_cm > MIN_POW_CM)
        .collect();

    if qualifying.is_empty() {
        let mut msg = format!(
            "**No pow day in the forecast** ({} — nothing > 1.0 in).",
            window.label()
        );
        if let Some(top) = entries.first() {
            msg.push_str(&format!(
                "\nHighest: **{}** on {} ({:.1} in)",
                top.mountain_name,
                top.date,
                cm_to_inches(top.score_cm)
            ));
        }
        return msg;
    }

    let mut lines = vec![format!(
        "**Top Pow Days — {}** *(day + prior day snow)*",
        window.label()
    )];
    for (idx, entry) in qualifying.iter().enumerate() {
        lines.push(format!(
            "{}. **{}** — {:.1} in ({}: {:.1} in + {:.1} in prior)",
            idx + 1,
            entry.mountain_name,
            cm_to_inches(entry.score_cm),
            entry.date,
            cm_to_inches(entry.day_cm),
            cm_to_inches(entry.prior_cm),
        ));
    }

    lines.join("\n")
}

/// Fetches 8 days (today + next 7) for all Epic Northeast mountains in one Open-Meteo
/// request and ranks the best pow day per mountain within `window`.
pub async fn fetch_pow_days(
    client: &reqwest::Client,
    window: PowWindow,
) -> Result<String, WeatherError> {
    let lats = MOUNTAINS
        .iter()
        .map(|m| m.lat.to_string())
        .collect::<Vec<String>>()
        .join(",");
    let lons = MOUNTAINS
        .iter()
        .map(|m| m.lon.to_string())
        .collect::<Vec<String>>()
        .join(",");

    let response = client
        .get(OPEN_METEO_URL)
        .query(&[
            ("latitude", lats.as_str()),
            ("longitude", lons.as_str()),
            ("daily", "snowfall_sum"),
            ("timezone", "America/New_York"),
            ("forecast_days", POW_FORECAST_DAYS),
        ])
        .send()
        .await
        .map_err(|_| WeatherError::RequestFailed)?
        .error_for_status()
        .map_err(|_| WeatherError::RequestFailed)?;

    let parsed: Vec<OpenMeteoResponse> = response
        .json()
        .await
        .map_err(|_| WeatherError::InvalidResponse)?;

    if parsed.len() != MOUNTAINS.len() {
        return Err(WeatherError::InvalidResponse);
    }

    let pairs: Vec<(&Mountain, &OpenMeteoResponse)> = MOUNTAINS.iter().zip(parsed.iter()).collect();
    let ranked = rank_pow_days(&pairs, window);
    Ok(format_pow_days(&ranked, window))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_cm_to_inches() {
        let inches = cm_to_inches(2.54);
        assert!((inches - 1.0).abs() < 1e-6);

        let zero = cm_to_inches(0.0);
        assert!((zero - 0.0).abs() < 1e-6);
    }

    #[test]
    fn finds_mountain_by_slug_or_name_case_insensitively() {
        assert_eq!(find_mountain("okemo").map(|m| m.name), Some("Okemo"));
        assert_eq!(find_mountain("Crotched").map(|m| m.slug), Some("crotched"));
        assert_eq!(find_mountain("  SUNAPEE ").map(|m| m.name), Some("Sunapee"));
        assert_eq!(find_mountain("stowe").map(|m| m.name), Some("Stowe"));
        assert_eq!(
            find_mountain("Mount Snow").map(|m| m.slug),
            Some("mount-snow")
        );
        assert_eq!(find_mountain("attitash").map(|m| m.name), Some("Attitash"));
        assert_eq!(find_mountain("WILDCAT").map(|m| m.name), Some("Wildcat"));
        assert_eq!(find_mountain("hunter").map(|m| m.name), Some("Hunter"));
        assert!(find_mountain("unknown-peak").is_none());
    }

    #[test]
    fn formats_single_mountain_forecast_and_handles_nulls() {
        let forecast = OpenMeteoResponse {
            daily: DailyForecast {
                time: vec![
                    "2026-12-28".to_string(),
                    "2026-12-29".to_string(),
                    "2026-12-30".to_string(),
                ],
                snowfall_sum: vec![Some(12.7), None, Some(2.54)],
            },
        };

        let text = format_mountain_forecast("Okemo", &forecast);
        assert!(text.contains("**Okemo — 3-day snowfall forecast:**"));
        assert!(text.contains("- 2026-12-28: 5.0 in"));
        assert!(text.contains("- 2026-12-29: 0.0 in"));
        assert!(text.contains("- 2026-12-30: 1.0 in"));
        assert!(text.contains("**Total:** 6.0 in"));
    }

    #[test]
    fn formats_all_mountains_summary() {
        let okemo = OpenMeteoResponse {
            daily: DailyForecast {
                time: vec!["2026-12-28".to_string()],
                snowfall_sum: vec![Some(10.16)],
            },
        };
        let stowe = OpenMeteoResponse {
            daily: DailyForecast {
                time: vec!["2026-12-28".to_string()],
                snowfall_sum: vec![Some(5.08)],
            },
        };

        let summary =
            format_all_mountains_summary(&[(&MOUNTAINS[0], &okemo), (&MOUNTAINS[1], &stowe)]);
        assert!(summary.contains("- Okemo: 4.0 in"));
        assert!(summary.contains("- Stowe: 2.0 in"));
    }

    #[test]
    fn parses_pow_window_options() {
        assert_eq!(
            PowWindow::from_option("tomorrow"),
            Some(PowWindow::Tomorrow)
        );
        assert_eq!(PowWindow::from_option("3d"), Some(PowWindow::ThreeDays));
        assert_eq!(PowWindow::from_option("5D"), Some(PowWindow::FiveDays));
        assert_eq!(PowWindow::from_option(" 7d "), Some(PowWindow::SevenDays));
        assert_eq!(PowWindow::from_option("2w"), None);
    }

    #[test]
    fn ranks_pow_days_with_prior_day_and_filters_threshold() {
        let dates = vec![
            "2026-12-29".to_string(),
            "2026-12-30".to_string(),
            "2026-12-31".to_string(),
            "2027-01-01".to_string(),
        ];

        // Okemo: 1.0 in today + 2.0 in tomorrow = 3.0 in on 12-30 (ties with 12-31 -> keeps 12-30)
        let okemo = OpenMeteoResponse {
            daily: DailyForecast {
                time: dates.clone(),
                snowfall_sum: vec![Some(2.54), Some(5.08), Some(2.54), Some(0.0)],
            },
        };
        // Stowe: 2.5 in on 12-31 + 4.0 in on 01-01 = 6.5 in on 01-01
        let stowe = OpenMeteoResponse {
            daily: DailyForecast {
                time: dates.clone(),
                snowfall_sum: vec![Some(0.0), None, Some(6.35), Some(10.16)],
            },
        };
        // Crotched: exact 1.0 in (2.54 cm) should be filtered out (strictly > 1.0 in)
        let crotched = OpenMeteoResponse {
            daily: DailyForecast {
                time: dates,
                snowfall_sum: vec![Some(1.27), Some(1.27), Some(0.0), Some(0.0)],
            },
        };

        let ranked = rank_pow_days(
            &[
                (&MOUNTAINS[0], &okemo),
                (&MOUNTAINS[1], &stowe),
                (&MOUNTAINS[2], &crotched),
            ],
            PowWindow::ThreeDays,
        );

        assert_eq!(ranked.len(), 3);
        assert_eq!(ranked[0].mountain_name, "Stowe");
        assert_eq!(ranked[0].date, "2027-01-01");
        assert_eq!(ranked[1].mountain_name, "Okemo");
        assert_eq!(ranked[1].date, "2026-12-30"); // earlier date wins tie
        assert_eq!(ranked[2].mountain_name, "Crotched");

        let formatted = format_pow_days(&ranked, PowWindow::ThreeDays);
        assert!(formatted.contains("1. **Stowe** — 6.5 in (2027-01-01: 4.0 in + 2.5 in prior)"));
        assert!(formatted.contains("2. **Okemo** — 3.0 in (2026-12-30: 2.0 in + 1.0 in prior)"));
        assert!(!formatted.contains("Crotched"));
    }

    #[test]
    fn formats_no_pow_day_message_with_highest_mountain() {
        let entries = vec![PowDayEntry {
            mountain_name: "Stowe",
            date: "2026-12-31".to_string(),
            day_cm: 1.524,
            prior_cm: 0.0,
            score_cm: 1.524, // 0.6 in
        }];

        let msg = format_pow_days(&entries, PowWindow::FiveDays);
        assert!(msg.contains("**No pow day in the forecast** (Next 5 days — nothing > 1.0 in)."));
        assert!(msg.contains("Highest: **Stowe** on 2026-12-31 (0.6 in)"));
    }
}
