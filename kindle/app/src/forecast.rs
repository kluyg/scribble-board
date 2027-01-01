//! What Open-Meteo says about the weather, and what to call it.
//!
//! A forecast has every hour of a week, so it can be shown for hours or days without
//! asking again.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::time::Local;

/// A town, as found by its name.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Place {
    pub name: String,
    #[serde(rename = "admin1", default)]
    pub region: String,
    #[serde(default)]
    pub country: String,
    #[serde(default)]
    pub country_code: String,
    pub latitude: f64,
    pub longitude: f64,
}

impl Place {
    /// To tell it from others with the same name.
    pub fn full_name(&self) -> String {
        let mut name = self.name.clone();
        for part in [&self.region, &self.country] {
            if !part.is_empty() && *part != self.name {
                name += ", ";
                name += part;
            }
        }
        name
    }

    /// Where people are used to °F.
    pub fn uses_fahrenheit(&self) -> bool {
        ["US", "BS", "BZ", "KY", "PW", "FM", "MH", "LR"].contains(&self.country_code.as_str())
    }
}

/// Times are in seconds since 1970, and temperatures in °C.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Hour {
    pub time: u64,
    pub temperature: f32,
    pub code: u8,
    pub daylight: bool,
    /// Chance of rain or snow, in percent.
    pub rain: Option<u8>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Day {
    /// When it begins.
    pub time: u64,
    pub low: f32,
    pub high: f32,
    pub code: u8,
    pub rain: Option<u8>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Forecast {
    pub hours: Vec<Hour>,
    pub days: Vec<Day>,
}

fn at(seconds: u64) -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(seconds)
}

fn seconds(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()
}

impl Forecast {
    /// The hour that it is now, or `None` once the forecast is too old.
    pub fn now(&self, now: SystemTime) -> Option<&Hour> {
        let now = seconds(now);
        self.hours.iter().rfind(|hour| hour.time <= now).filter(|hour| now < hour.time + 3600)
    }

    /// Every third hour, starting two to three hours ahead.
    pub fn later(&self, now: SystemTime) -> impl Iterator<Item = &Hour> {
        let now = seconds(now);
        self.hours.iter().filter(move |hour| hour.time > now).skip(2).step_by(3)
    }

    /// Today, if it is in the forecast, and the days after it.
    pub fn days(&self, now: SystemTime) -> (Option<&Day>, impl Iterator<Item = &Day>) {
        let today = Local::new(now).day();
        let day = |day: &Day| Local::new(day.noon()).day();
        (
            self.days.iter().find(|d| day(d) == today),
            self.days.iter().filter(move |d| day(d) > today),
        )
    }
}

impl Day {
    /// Safely within the day, even if the Kindle doesn't know of a summer time.
    pub fn noon(&self) -> SystemTime {
        at(self.time + 12 * 3600)
    }
}

impl Hour {
    pub fn start(&self) -> SystemTime {
        at(self.time)
    }
}

pub fn search_url(name: &str) -> String {
    let mut url = "https://geocoding-api.open-meteo.com/v1/search?count=5&language=en&name=".to_owned();
    for byte in name.trim().bytes() {
        match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'.' | b'_' => url.push(byte.into()),
            _ => url += &format!("%{byte:02X}"),
        }
    }
    url
}

pub fn forecast_url(place: &Place) -> String {
    // Two digits are within a kilometer. Nobody needs to know more exactly.
    format!(
        "https://api.open-meteo.com/v1/forecast?latitude={:.2}&longitude={:.2}\
         &hourly=temperature_2m,weather_code,is_day,precipitation_probability\
         &daily=weather_code,temperature_2m_max,temperature_2m_min,precipitation_probability_max\
         &timeformat=unixtime&timezone=auto&forecast_days=7",
        place.latitude, place.longitude
    )
}

/// Nothing found is an empty list.
pub fn read_places(json: &str) -> serde_json::Result<Vec<Place>> {
    #[derive(Deserialize)]
    struct Answer {
        #[serde(default)]
        results: Vec<Place>,
    }
    Ok(serde_json::from_str::<Answer>(json)?.results)
}

pub fn read_forecast(json: &str) -> serde_json::Result<Forecast> {
    /// Anything can be missing at the end of the week.
    type Column = Vec<Option<f32>>;
    #[derive(Deserialize)]
    struct Hourly {
        time: Vec<u64>,
        temperature_2m: Column,
        weather_code: Column,
        is_day: Column,
        precipitation_probability: Column,
    }
    #[derive(Deserialize)]
    struct Daily {
        time: Vec<u64>,
        weather_code: Column,
        temperature_2m_max: Column,
        temperature_2m_min: Column,
        precipitation_probability_max: Column,
    }
    #[derive(Deserialize)]
    struct Answer {
        hourly: Hourly,
        daily: Daily,
    }
    let Answer { hourly, daily } = serde_json::from_str(json)?;
    let get = |column: &Column, index: usize| column.get(index).copied().flatten();
    let percent = |column: &Column, index| get(column, index).map(|rain| rain as u8);
    let hours = hourly.time.iter().enumerate().filter_map(|(n, &time)| {
        Some(Hour {
            time,
            temperature: get(&hourly.temperature_2m, n)?,
            code: get(&hourly.weather_code, n)? as u8,
            daylight: get(&hourly.is_day, n) != Some(0.0),
            rain: percent(&hourly.precipitation_probability, n),
        })
    });
    let days = daily.time.iter().enumerate().filter_map(|(n, &time)| {
        Some(Day {
            time,
            low: get(&daily.temperature_2m_min, n)?,
            high: get(&daily.temperature_2m_max, n)?,
            code: get(&daily.weather_code, n)? as u8,
            rain: percent(&daily.precipitation_probability_max, n),
        })
    });
    Ok(Forecast { hours: hours.collect(), days: days.collect() })
}

/// Like "-3°", with a real minus sign.
pub fn degrees(celsius: f32, fahrenheit: bool) -> String {
    let value = if fahrenheit { celsius * 1.8 + 32.0 } else { celsius };
    format!("{}°", value.round() as i32).replace('-', "\u{2212}")
}

/// A name for a WMO weather code, and its picture.
pub fn describe(code: u8, daylight: bool) -> (&'static str, &'static str) {
    match code {
        0 if daylight => ("Sunny", SUN),
        0 => ("Clear", MOON),
        1 if daylight => ("Mostly sunny", SUN_AND_CLOUD),
        1 => ("Mostly clear", MOON_AND_CLOUD),
        2 if daylight => ("Partly cloudy", SUN_AND_CLOUD),
        2 => ("Partly cloudy", MOON_AND_CLOUD),
        3 => ("Cloudy", CLOUD),
        45 | 48 => ("Fog", FOG),
        51..=55 => ("Drizzle", DRIZZLE),
        56 | 57 => ("Freezing drizzle", DRIZZLE),
        61 => ("Light rain", RAIN),
        63 => ("Rain", RAIN),
        65 => ("Heavy rain", RAIN),
        66 | 67 => ("Freezing rain", RAIN),
        71 => ("Light snow", SNOW),
        73 | 77 => ("Snow", SNOW),
        75 => ("Heavy snow", SNOW),
        80 | 81 => ("Showers", RAIN),
        82 => ("Heavy showers", RAIN),
        85 | 86 => ("Snow showers", SNOW),
        95 => ("Thunderstorm", THUNDER),
        96..=99 => ("Thunderstorm and hail", THUNDER),
        _ => ("", ""),
    }
}

// Lines on a grid of 100 by 100.
const SUN: &str = "M 69 50 A 19 19 0 0 1 31 50 A 19 19 0 0 1 69 50 Z M 50 8 V 20 M 50 80 V 92 M 8 50 H 20 M 80 50 H 92 M 20 20 L 29 29 M 71 71 L 80 80 M 20 80 L 29 71 M 71 29 L 80 20";
const MOON: &str = "M 58 14 A 37 37 0 1 0 86 60 A 33 33 0 0 1 58 14 Z";
const CLOUD: &str = "M 26 78 A 18 18 0 0 1 24 42 A 26 26 0 0 1 73 40 A 19 19 0 0 1 76 78 Z";
const SUN_AND_CLOUD: &str = "M 36 86 A 15 15 0 0 1 35 56 A 21 21 0 0 1 75 54 A 16 16 0 0 1 78 86 Z M 22 50 A 18 18 0 1 1 52 31 M 35 4 V 12 M 4 36 H 12 M 13 14 L 19 20 M 57 14 L 51 20 M 13 58 L 18 53";
const MOON_AND_CLOUD: &str = "M 36 86 A 15 15 0 0 1 35 56 A 21 21 0 0 1 75 54 A 16 16 0 0 1 78 86 Z M 18 50 A 23 23 0 0 1 28 10 A 21 21 0 0 0 48 31";
const FOG: &str = "M 26 60 A 17 17 0 0 1 24 26 A 25 25 0 0 1 72 24 A 18 18 0 0 1 76 60 Z M 14 75 H 86 M 26 90 H 74";
const DRIZZLE: &str = "M 26 60 A 17 17 0 0 1 24 26 A 25 25 0 0 1 72 24 A 18 18 0 0 1 76 60 Z M 32 74 L 30 80 M 52 74 L 50 80 M 72 74 L 70 80 M 41 88 L 39 94 M 61 88 L 59 94";
const RAIN: &str = "M 26 60 A 17 17 0 0 1 24 26 A 25 25 0 0 1 72 24 A 18 18 0 0 1 76 60 Z M 33 72 L 26 92 M 53 72 L 46 92 M 73 72 L 66 92";
const SNOW: &str = "M 26 60 A 17 17 0 0 1 24 26 A 25 25 0 0 1 72 24 A 18 18 0 0 1 76 60 Z M 30 74 V 90 M 23 78 L 37 86 M 23 86 L 37 78 M 68 74 V 90 M 61 78 L 75 86 M 61 86 L 75 78 M 49 80 V 96 M 42 84 L 56 92 M 42 92 L 56 84";
const THUNDER: &str = "M 26 60 A 17 17 0 0 1 24 26 A 25 25 0 0 1 72 24 A 18 18 0 0 1 76 60 Z M 53 68 L 42 82 H 56 L 45 96";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_open_meteo_sends() {
        // As in its documentation. Fields without a value are left out or null.
        let places = read_places(
            r#"{"results":[{"id":1,"name":"Springfield","latitude":1.5,"longitude":-2.25,
            "country_code":"US","admin1":"Somewhere","country":"United States"},
            {"id":2,"name":"Lima","latitude":1,"longitude":2}],"generationtime_ms":0.5}"#,
        )
        .unwrap();
        assert_eq!(places[0].full_name(), "Springfield, Somewhere, United States");
        assert!(places[0].uses_fahrenheit() && !places[1].uses_fahrenheit());
        assert_eq!(places[1].full_name(), "Lima");
        assert!(read_places(r#"{"generationtime_ms":0.5}"#).unwrap().is_empty());
        assert!(read_places("<html>Log in to this network</html>").is_err());
        assert!(forecast_url(&places[0]).contains("latitude=1.50&longitude=-2.25&"));

        let forecast = read_forecast(
            r#"{"latitude":1.5,"utc_offset_seconds":0,"hourly_units":{"time":"unixtime"},
            "hourly":{"time":[0,3600,7200],"temperature_2m":[-0.4,1.6,null],
            "weather_code":[0,61,null],"is_day":[0,1,1],"precipitation_probability":[null,45,1]},
            "daily":{"time":[0],"weather_code":[61],"temperature_2m_max":[2.1],
            "temperature_2m_min":[-3.2],"precipitation_probability_max":[45]}}"#,
        )
        .unwrap();
        assert_eq!(forecast.hours.len(), 2);
        assert_eq!((forecast.hours[0].daylight, forecast.hours[0].rain), (false, None));
        assert_eq!((forecast.hours[1].code, forecast.hours[1].rain), (61, Some(45)));
        assert_eq!((forecast.days[0].high, forecast.days[0].low), (2.1, -3.2));
        assert!(read_forecast(r#"{"error":true,"reason":"no"}"#).is_err());

        assert_eq!(forecast.now(at(3599)).unwrap().time, 0);
        assert_eq!(forecast.now(at(3600)).unwrap().time, 3600);
        assert!(forecast.now(at(7200)).is_none(), "too old");
    }

    #[test]
    fn writes_addresses_and_temperatures() {
        assert!(search_url(" São João & co ").ends_with("&name=S%C3%A3o%20Jo%C3%A3o%20%26%20co"));
        assert_eq!(degrees(-0.4, false), "0°");
        assert_eq!(degrees(-3.2, false), "\u{2212}3°");
        assert_eq!(degrees(-3.2, true), "26°");
    }
}
