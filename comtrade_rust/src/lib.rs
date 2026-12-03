// comtrade_rust/src/lib.rs
// This file is the main entry point for the Rust code that is compiled to WebAssembly.
// This file exists to parse COMTRADE files and return the information to the Svelte frontend.
// RELEVANT FILES: app/src/routes/info/+page.svelte, app/src/routes/waveform/+page.svelte, app/src/lib/components/AnalogWaveform.svelte

use chrono::{FixedOffset, NaiveDateTime, Timelike};
use comtrade::{Comtrade, ComtradeParserBuilder, DataFormat, StatusChannel};
use encoding_rs::Encoding;
use js_sys::{Float64Array, Reflect};
use regex::bytes::Regex as BytesRegex;
use serde::Serialize;
use std::collections::BTreeSet;
use wasm_bindgen::prelude::*;

pub const GIT_HASH: &str = env!("GIT_HASH");

/// A voltage sag is reported when the one-cycle RMS drops below this
/// fraction of the nominal (first cycle) RMS.
const SAG_THRESHOLD: f64 = 0.8;

// NOTE: this module must never panic. On wasm32 a panic is an abort (a trap),
// not an unwind, so `catch_unwind` cannot catch it. A trap can leave the WASM
// module broken until the page is reloaded. Every failure is returned as an `Err`.
#[derive(Debug, thiserror::Error)]
pub enum WasmComtradeError {
    #[error("Parse error: {0}")]
    ParseError(String),
    #[error("Invalid file combination: {0}")]
    InvalidFileCombination(String),
    #[error("Serialization error: {0}")]
    SerializationError(String),
}

impl From<WasmComtradeError> for JsValue {
    fn from(wasm: WasmComtradeError) -> Self {
        let err = js_sys::Error::new(&wasm.to_string());
        err.set_name("WasmComtradeError");
        err.into()
    }
}

fn data_format_to_str(format: &DataFormat) -> &'static str {
    match format {
        DataFormat::Ascii => "ASCII",
        DataFormat::Binary16 => "BINARY",
        DataFormat::Binary32 => "BINARY32",
        DataFormat::Float32 => "FLOAT32",
    }
}

/// Formats a COMTRADE date/time for display, exactly as the recorder wrote it.
///
/// The time is *not* converted to the viewer's time zone: the recorder's
/// clock is what matters when comparing events. Microseconds are always
/// shown, nanoseconds when the file has them. The UTC offset comes from the
/// file (2013 revision). Older files do not record it, and we say so.
fn format_time(time: NaiveDateTime, offset: Option<FixedOffset>) -> String {
    let fraction = if time.nanosecond().is_multiple_of(1000) {
        "%.6f"
    } else {
        "%.9f"
    };
    let text = time
        .format(&format!("%Y-%m-%d %H:%M:%S{fraction}"))
        .to_string();
    match offset {
        Some(offset) => format!("{text} UTC{offset}"),
        None => format!("{text} (recorder time, UTC offset not in file)"),
    }
}

/// Returns the channel indexes that are used more than once, in order.
fn duplicate_indexes(indexes: impl Iterator<Item = usize>) -> BTreeSet<usize> {
    let mut seen = BTreeSet::new();
    indexes.filter(|&index| !seen.insert(index)).collect()
}

/// Represents a single analog channel from a COMTRADE file, formatted for serialization.
#[derive(Serialize, Clone)]
pub struct SerializableAnalogChannel {
    /// The channel index number.
    pub index: u32,
    /// The name of the analog channel.
    pub name: String,
    /// The units of measurement for the channel (e.g., "V", "A").
    pub units: String,
    /// The minimum value recorded for this channel.
    pub min_value: f64,
    /// The maximum value recorded for this channel.
    pub max_value: f64,
    /// The multiplier to apply to the channel's data values.
    pub multiplier: f64,
    /// The offset to add to the channel's data values.
    pub offset_adder: f64,
    /// The phase of the channel (e.g., "A", "B", "C").
    pub phase: String,
    /// The component of the power system circuit being monitored.
    pub circuit_component_being_monitored: String,
    /// The waveform data for this channel. `NaN` marks a missing sample.
    ///
    /// Skipped by serde: `to_js` sends it as a `Float64Array`. Primary and
    /// secondary values, and skewed timestamps, are computed in JS from the
    /// factors below, only for the channels that are plotted.
    #[serde(skip)]
    pub values: Vec<f64>,
    /// The scaling mode (e.g., "Primary", "Secondary").
    pub scaling_mode: String,
    /// The primary factor.
    pub primary_factor: f64,
    /// The secondary factor.
    pub secondary_factor: f64,
    /// The skew offset in microseconds.
    pub skew: f64,
}

/// Represents a single digital channel from a COMTRADE file, formatted for serialization.
#[derive(Serialize, Clone)]
pub struct SerializableDigitalChannel {
    /// The channel index number.
    pub index: u32,
    /// The name of the digital channel.
    pub name: String,
    /// The initial value of the channel.
    pub initial_value: u8,
}

impl From<&StatusChannel> for SerializableDigitalChannel {
    fn from(channel: &StatusChannel) -> Self {
        Self {
            index: channel.config.index.get() as u32,
            name: channel.config.name.clone(),
            initial_value: channel.config.normal_status_value,
        }
    }
}

/// Contains the parsed information from a COMTRADE file.
#[derive(Serialize)]
pub struct ComtradeInfo {
    /// The name of the substation or station where the recording was made.
    pub station: String,

    /// The identifier of the recording device (recorder ID).
    pub recording_device_id: String,

    /// Start time of the recording, ready for display (see `format_time`).
    pub start_time: String,

    /// Trigger time of the recorded event, ready for display (see `format_time`).
    pub trigger_time: String,

    /// The data format of the DAT file (e.g., "ASCII", "BINARY").
    pub data_format: String,

    /// The nominal line frequency in Hz (e.g., 50.0 or 60.0).
    pub frequency: f64,

    /// A list of the analog channels present in the file, with metadata and
    /// sample values for each channel.
    pub analog_channels: Vec<SerializableAnalogChannel>,

    /// A list of the digital/status channels present in the file. Each entry
    /// contains basic metadata (index, name, initial value).
    pub digital_channels: Vec<SerializableDigitalChannel>,

    /// Absolute time of every sample, as Unix seconds with microsecond
    /// precision, so the graphs show the recording's own clock time. Built from
    /// the start time plus the library's sample times, which come from the
    /// sampling rates, or from the DAT file timestamps when there is no fixed
    /// sampling rate. Aligns with the per-channel sample arrays.
    ///
    /// Skipped by serde: `to_js` sends it as a `Float64Array`.
    #[serde(skip)]
    pub timestamps: Vec<f64>,

    /// Non-fatal warnings encountered during parsing or analysis. These are
    /// intended to surface issues the user should be aware of (e.g. unexpected
    /// line frequency, missing trip signal after a detected sag) but which do
    /// not prevent returning a usable analysis.
    pub warnings: Vec<String>,

    /// Parsing or validation errors detected that indicate structural problems
    /// with the input file or clear mismatches (for example: declared total
    /// channel count not matching parsed channels). Presence of items here
    /// indicates the file may not be fully trustworthy or correctly formatted.
    pub errors: Vec<String>,

    /// Notes produced by automated analysis routines. These are informational
    /// observations such as "possible voltage sag detected" or "relay trip
    /// signal detected" and are intended to help an engineer quickly review
    /// noteworthy events in the recording.
    pub analysis_notes: Vec<String>,

    /// Absolute trigger time as Unix seconds, on the same time axis as `timestamps`.
    pub trigger_timestamp: f64,
}

/// Parses a COMTRADE file from its constituent parts.
///
/// Accepts either a single CFF file, or a pair of CFG and DAT files.
///
/// # Arguments
///
/// * `cfg_file` - An optional byte array of the .cfg file content.
/// * `dat_file` - An optional byte array of the .dat file content.
/// * `cff_file` - An optional byte array of the .cff file content.
/// * `encoding_label` - An optional string label for the text encoding of the CFG file (e.g., "utf-8", "latin1").
///   Defaults to UTF-8 if not provided.
///
/// # Returns
///
/// A `JsValue` containing the serialized `ComtradeInfo` on success, or a `JsValue` with an error message on failure.
#[wasm_bindgen]
pub fn parse_comtrade(
    cfg_file: Option<Box<[u8]>>,
    dat_file: Option<Box<[u8]>>,
    cff_file: Option<Box<[u8]>>,
    encoding_label: Option<String>,
) -> Result<JsValue, WasmComtradeError> {
    let encoding = encoding_label
        .as_deref()
        .and_then(|label| Encoding::for_label(label.as_bytes()))
        .unwrap_or(encoding_rs::UTF_8);

    let comtrade = parse_files(cfg_file, dat_file, cff_file, encoding)?;
    let info = build_info(comtrade);
    to_js(&info).map_err(|e| WasmComtradeError::SerializationError(format!("{e:?}")))
}

/// Converts the result to a JS object.
///
/// The big number arrays (timestamps and channel values) become
/// `Float64Array`s: one block of 8 bytes per sample. serde would make a JS
/// Array with one boxed number per sample, which uses several times more
/// memory and is much slower to create.
fn to_js(info: &ComtradeInfo) -> Result<JsValue, JsValue> {
    let js = serde_wasm_bindgen::to_value(info)?;
    Reflect::set(
        &js,
        &"timestamps".into(),
        &Float64Array::from(info.timestamps.as_slice()),
    )?;

    let channels = Reflect::get(&js, &"analog_channels".into())?;
    for (i, channel) in info.analog_channels.iter().enumerate() {
        let js_channel = Reflect::get_u32(&channels, i as u32)?;
        let values = Float64Array::from(channel.values.as_slice());
        Reflect::set(&js_channel, &"values".into(), &values)?;
    }
    Ok(js)
}

/// The raw sections of a CFF file. Each slice starts on the line after its header.
#[derive(Default)]
struct CffSections<'a> {
    cfg: Option<&'a [u8]>,
    dat: Option<&'a [u8]>,
    hdr: Option<&'a [u8]>,
    inf: Option<&'a [u8]>,
}

/// Splits a CFF file into its CFG, DAT, HDR and INF sections.
/// We split on bytes (not text), because the DAT section can be binary.
fn split_cff(data: &[u8]) -> CffSections<'_> {
    // Matches headers like "--- file type: DAT FLOAT32: 4214 ---".
    // The regex is a constant and known to be valid, so `unwrap` cannot fail here.
    let re = BytesRegex::new(r"(?im-u)^---\s*file type:\s*(?P<file_type>[a-z]+).*?---").unwrap();

    let mut sections = CffSections::default();
    let matches: Vec<_> = re.find_iter(data).collect();
    for (i, m) in matches.iter().enumerate() {
        let header = &data[m.start()..m.end()];
        // `header` was matched by `re`, so it always has captures.
        let caps = re.captures(header).unwrap();
        let file_type = String::from_utf8_lossy(&caps["file_type"]).to_lowercase();

        // A section runs until the next header, or to the end of the file.
        let next_start = matches.get(i + 1).map_or(data.len(), |next| next.start());
        let rest = &data[m.end()..next_start];

        // Skip the line ending of the header line itself. This matters for
        // binary DAT data: 1-2 extra bytes at the start would shift every
        // record, and all values would be garbage.
        let content = rest
            .strip_prefix(b"\r\n")
            .or_else(|| rest.strip_prefix(b"\n"))
            .unwrap_or(rest);

        match file_type.as_str() {
            "cfg" => sections.cfg = Some(content),
            "dat" => sections.dat = Some(content),
            "hdr" => sections.hdr = Some(content),
            "inf" => sections.inf = Some(content),
            _ => {}
        }
    }
    sections
}

/// Turns the uploaded file bytes into a parsed `Comtrade` struct.
/// Accepts either a CFF file, or a CFG and DAT pair. Never panics.
fn parse_files(
    cfg_file: Option<Box<[u8]>>,
    dat_file: Option<Box<[u8]>>,
    cff_file: Option<Box<[u8]>>,
    encoding: &'static Encoding,
) -> Result<Comtrade, WasmComtradeError> {
    let result = if let Some(cff_data) = cff_file {
        // CFF files can contain binary data (DAT part), so we split it into components first.
        // Only the text sections are decoded with the chosen encoding.
        let CffSections {
            cfg: cfg_raw,
            dat: dat_raw,
            hdr: hdr_raw,
            inf: inf_raw,
        } = split_cff(&cff_data);

        let Some(cfg_bytes) = cfg_raw else {
            return Err(WasmComtradeError::InvalidFileCombination(
                "No CFG section found in CFF file.".to_string(),
            ));
        };

        let cfg = {
            let s = encoding.decode(cfg_bytes).0;
            let mut lines: Vec<_> = s.lines().filter(|l| !l.trim().is_empty()).collect();
            lines.push(""); // Add trailing blank line
            lines.join("\r\n")
        };

        let mut builder =
            ComtradeParserBuilder::new().cfg_file(std::io::Cursor::new(cfg.into_bytes()));

        if let Some(dat_bytes) = dat_raw {
            builder = builder.dat_file(std::io::Cursor::new(dat_bytes.to_vec()));
        }
        if let Some(hdr) = hdr_raw {
            let hdr = encoding.decode(hdr).0.into_owned();
            builder = builder.hdr_file(std::io::Cursor::new(hdr.into_bytes()));
        }
        if let Some(inf) = inf_raw {
            let inf = encoding.decode(inf).0.into_owned();
            builder = builder.inf_file(std::io::Cursor::new(inf.into_bytes()));
        }

        builder.build().parse()
    } else if let (Some(cfg_data), Some(dat_data)) = (cfg_file, dat_file) {
        let (decoded_cfg, _, _) = encoding.decode(&cfg_data);
        let cfg_reader = std::io::Cursor::new(decoded_cfg.into_owned().into_bytes());
        let dat_reader = std::io::Cursor::new(dat_data.into_vec()); // DAT file is binary
        ComtradeParserBuilder::new()
            .cfg_file(cfg_reader)
            .dat_file(dat_reader)
            .build()
            .parse()
    } else {
        return Err(WasmComtradeError::InvalidFileCombination(
            "either a CFF file, or both a CFG and a DAT file must be provided.".to_string(),
        ));
    };

    result.map_err(|e| WasmComtradeError::ParseError(format!("{:?}", e)))
}

/// The recording start time as Unix seconds, with microsecond precision.
///
/// COMTRADE times have no time zone, so they are read as UTC. The graphs show
/// them in UTC too, so the axis shows the recorder's own clock time.
fn start_time_seconds(comtrade: &Comtrade) -> f64 {
    comtrade.start_time.and_utc().timestamp_micros() as f64 / 1_000_000.0
}

/// Seconds from the recording start to the trigger.
/// Uses microseconds, because protection events need sub-millisecond precision.
fn trigger_offset_seconds(comtrade: &Comtrade) -> f64 {
    (comtrade.trigger_time - comtrade.start_time)
        .num_microseconds()
        .map_or(0.0, |us| us as f64 / 1_000_000.0)
}

/// Looks for a voltage sag: the RMS over one power cycle dropping below
/// `SAG_THRESHOLD` of the RMS of the first full cycle (the pre-fault level).
///
/// The window is one cycle in *time* (`period` seconds), not a fixed number
/// of samples. A window shorter than a cycle gives an RMS that swings with
/// the phase angle, which looks like a sag on a healthy voltage. Using time
/// also keeps the window right in multi-rate files.
///
/// Missing samples (NaN) are skipped. Without that, one NaN would make the
/// running sum NaN forever, and every later sag would be silently missed.
///
/// Returns the index of the sample where the sag was detected. The sag
/// started at most one cycle before that sample.
fn detect_sag(values: &[f64], timestamps: &[f64], period: f64) -> Option<usize> {
    // A small tolerance, so float rounding cannot add or drop a sample at the
    // window edge. With it, a uniformly sampled cycle holds exactly N samples.
    let span = period - 1e-9;

    // Running sum of squares and number of valid (non-NaN) samples in the
    // window. The window holds samples `start..=i`.
    let mut sum_sq = 0.0;
    let mut count = 0usize;
    let mut start = 0usize;
    let mut threshold = None;

    for (i, (&value, &t)) in values.iter().zip(timestamps).enumerate() {
        if !value.is_nan() {
            sum_sq += value * value;
            count += 1;
        }

        // Drop the samples that are one full cycle or more older than sample `i`.
        // `start` never passes `i`, because `t - t` is 0, which is below `span`.
        while t - timestamps[start] >= span {
            let old = values[start];
            if !old.is_nan() {
                sum_sq -= old * old;
                count -= 1; // `old` was counted when it entered the window.
            }
            start += 1;
        }
        // Floating-point rounding can push the sum slightly below zero.
        sum_sq = sum_sq.max(0.0);

        // Until a sample has been dropped, the window is shorter than a cycle.
        if start == 0 || count == 0 {
            continue;
        }

        let rms = (sum_sq / count as f64).sqrt();
        match threshold {
            // The first full cycle sets the nominal level.
            None => threshold = Some(rms * SAG_THRESHOLD),
            Some(threshold) if rms < threshold => return Some(i),
            Some(_) => {}
        }
    }
    None
}

/// Finds the first time a trip channel *changes* from its normal state to
/// active, at or after time `from`.
///
/// The normal state comes from the CFG file, so active-low contacts (normal
/// state 1) work too. A channel that is already active before `from` does not
/// count: only a change is a trip.
fn first_trip(channel: &StatusChannel, timestamps: &[f64], from: f64) -> Option<f64> {
    let normal = channel.config.normal_status_value;
    channel
        .data
        .windows(2)
        .zip(timestamps.iter().skip(1))
        .find(|&(pair, &t)| t >= from && pair[0] == normal && pair[1] != normal)
        .map(|(_, &t)| t)
}

/// Builds the result sent to the frontend: channel data, timestamps and
/// simple automated analysis. Never panics: every lookup uses `get` or `zip`.
///
/// Takes ownership of `comtrade`, so the sample data is moved into the
/// result instead of copied. For big recordings that halves peak memory.
fn build_info(comtrade: Comtrade) -> ComtradeInfo {
    // Sample times from the library, in seconds since the first sample. The
    // library uses the sampling rates, or the DAT timestamps when there is no
    // fixed rate, and applies the timestamp multiplier. One entry per sample.
    // The analysis below works on these relative times, so the notes give
    // seconds from the recording start.
    let timestamps = &comtrade.timestamps;

    let digital_channels: Vec<SerializableDigitalChannel> = comtrade
        .status_channels
        .iter()
        .map(SerializableDigitalChannel::from)
        .collect();

    let mut warnings = Vec::new();
    let mut errors = Vec::new();
    let mut analysis_notes = Vec::new();

    let actual_total_channels = comtrade.analog_channels.len() + comtrade.status_channels.len();
    if comtrade.declared_total_channels != actual_total_channels {
        errors.push(format!(
            "The total number of channels ({}) does not match the sum of analog ({}) and digital ({}) channels.",
            comtrade.declared_total_channels,
            comtrade.analog_channels.len(),
            comtrade.status_channels.len()
        ));
    }

    // Every channel must have its own index. The parser accepts duplicates,
    // but then it is unclear which channel a value or a trip belongs to.
    let analog_indexes = comtrade
        .analog_channels
        .iter()
        .map(|ch| ch.config.index.get());
    let status_indexes = comtrade
        .status_channels
        .iter()
        .map(|ch| ch.config.index.get());
    for (kind, duplicates) in [
        ("analog", duplicate_indexes(analog_indexes)),
        ("digital", duplicate_indexes(status_indexes)),
    ] {
        for index in duplicates {
            errors.push(format!(
                "The {kind} channel index {index} is used more than once."
            ));
        }
    }

    // Check frequency
    if comtrade.line_frequency != 0.0
        && (comtrade.line_frequency - 50.0).abs() > 1.0
        && (comtrade.line_frequency - 60.0).abs() > 1.0
    {
        warnings.push(format!(
            "Unexpected frequency detected ({} Hz).",
            comtrade.line_frequency
        ));
    }

    // Sag detection needs the line frequency: the RMS window is one cycle long.
    let period = 1.0 / comtrade.line_frequency;
    if !(period.is_finite() && period > 0.0) {
        warnings.push(
            "The line frequency is not set, so voltage sag detection was skipped.".to_string(),
        );
    }

    // Detect a voltage sag on the first voltage channel that shows one.
    // Voltage channels are found by their unit only. Matching names (e.g. a
    // "v" in the name) also picked current channels like "Overcurrent".
    let mut sag = None;
    for ch in &comtrade.analog_channels {
        let units = ch.config.units.trim().to_lowercase();
        if !(period.is_finite() && period > 0.0) || !(units == "v" || units == "kv") {
            continue;
        }
        if let Some(&detected) =
            detect_sag(&ch.data, timestamps, period).and_then(|i| timestamps.get(i))
        {
            analysis_notes.push(format!(
                "Possible voltage sag on channel '{}', detected at {:.4} s after recording start \
                 (one-cycle RMS below {:.0}% of the first cycle). It started up to one cycle \
                 ({:.1} ms) earlier.",
                ch.config.name,
                detected,
                SAG_THRESHOLD * 100.0,
                period * 1000.0
            ));
            sag = Some(detected);
            break;
        }
    }

    // After a sag, look for the earliest trip on any "trip" channel.
    if let Some(detected) = sag {
        // The one-cycle RMS lags the real sag onset by up to one cycle. So the
        // onset lies between `earliest_onset` and `detected`. Searching from the
        // earliest onset also catches very fast trips.
        let earliest_onset = detected - period;
        let trip = comtrade
            .status_channels
            .iter()
            .filter(|ch| ch.config.name.to_lowercase().contains("trip"))
            .filter_map(|ch| first_trip(ch, timestamps, earliest_onset).map(|t| (ch, t)))
            .min_by(|a, b| a.1.total_cmp(&b.1));

        match trip {
            Some((channel, trip_time)) => {
                analysis_notes.push(format!(
                    "Relay trip signal '{}' detected at {:.4} s after recording start.",
                    channel.config.name, trip_time
                ));
                // Because the onset is only known within one cycle, the trip
                // delay is a range, not a single number.
                let min_delay = (trip_time - detected).max(0.0) * 1000.0;
                let max_delay = (trip_time - earliest_onset) * 1000.0;
                analysis_notes.push(format!(
                    "Trip delay: {:.1} to {:.1} ms after the sag started. Check if this is within acceptable limits.",
                    min_delay, max_delay
                ));
            }
            None => warnings.push("No trip signal detected after the voltage sag.".to_string()),
        }
    }

    // Everything that needs the whole `comtrade` is computed before the data
    // is moved out of it below.
    // The graphs get absolute times: the start time plus each relative time.
    let start = start_time_seconds(&comtrade);
    let trigger_timestamp = start + trigger_offset_seconds(&comtrade);
    let start_time = format_time(comtrade.start_time, comtrade.time_offset);
    let trigger_time = format_time(comtrade.trigger_time, comtrade.time_offset);
    let data_format = data_format_to_str(&comtrade.data_format).to_string();

    // Shift the times in place, so they are moved, not copied.
    let mut timestamps = comtrade.timestamps;
    for t in &mut timestamps {
        *t += start;
    }

    let analog_channels: Vec<SerializableAnalogChannel> = comtrade
        .analog_channels
        .into_iter()
        .map(|ch| SerializableAnalogChannel {
            index: ch.config.index.get() as u32,
            name: ch.config.name,
            units: ch.config.units,
            min_value: ch.config.min_value,
            max_value: ch.config.max_value,
            multiplier: ch.config.multiplier,
            offset_adder: ch.config.offset_adder,
            phase: ch.config.phase,
            circuit_component_being_monitored: ch.config.circuit_component_being_monitored,
            values: ch.data, // Moved, not copied.
            scaling_mode: match ch.config.scaling_mode {
                comtrade::AnalogScalingMode::Primary => "Primary".to_string(),
                comtrade::AnalogScalingMode::Secondary => "Secondary".to_string(),
            },
            primary_factor: ch.config.primary_factor,
            secondary_factor: ch.config.secondary_factor,
            skew: ch.config.skew,
        })
        .collect();

    ComtradeInfo {
        station: comtrade.station_name,
        recording_device_id: comtrade.recording_device_id,
        start_time,
        trigger_time,
        data_format,
        frequency: comtrade.line_frequency,
        analog_channels,
        digital_channels,
        timestamps,
        warnings,
        errors,
        analysis_notes,
        trigger_timestamp,
    }
}

/// Sets up a panic hook and logs the build info on WASM load
#[wasm_bindgen(start)]
pub fn start() {
    console_error_panic_hook::set_once();

    let version = env!("CARGO_PKG_VERSION");
    let msg = format!("comtrade_rust v{} ({})", version, GIT_HASH);
    let js_msg = JsValue::from_str(&msg);
    web_sys::console::info_1(&js_msg);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Parses an in-memory CFG/DAT pair, like the frontend does.
    fn parse(cfg: &str, dat: &str) -> Comtrade {
        parse_files(
            Some(cfg.as_bytes().into()),
            Some(dat.as_bytes().into()),
            None,
            encoding_rs::UTF_8,
        )
        .expect("parse")
    }

    /// `nrates = 0`: no fixed sampling rate, times come from the DAT file (in µs).
    /// Sample 3 has an empty VA field, which marks a missing sample.
    /// The trigger is 1 ms after the start.
    const CFG_NO_FIXED_RATE: &str = "STATION,DEV,1999\n\
        2,1A,1D\n\
        1,VA,A,Bus1,V,1.0,0.0,0,-32767,32767,1,1,P\n\
        1,TRIP,,Bus1,0\n\
        50\n\
        0\n\
        0,4\n\
        01/01/2020,00:00:00.000000\n\
        01/01/2020,00:00:00.001000\n\
        ASCII\n\
        1\n";
    const DAT_NO_FIXED_RATE: &str = "1,0,100,0\n2,250,100,0\n3,500,,0\n4,1250,100,1\n";

    /// 2020-01-01 00:00:00 UTC (the start time in the test files) as Unix seconds.
    const START_2020: f64 = 1_577_836_800.0;

    /// C1: this file used to panic (index out of bounds), which traps in WASM.
    /// C2: times must come from the DAT file, and the trigger offset must keep µs.
    /// The graph times are absolute: the start time plus the sample time. An
    /// f64 Unix time has a resolution of about 0.24 µs, so compare within 1 µs.
    #[test]
    fn no_fixed_rate_uses_dat_timestamps() {
        let info = build_info(parse(CFG_NO_FIXED_RATE, DAT_NO_FIXED_RATE));
        let expected = [0.0, 0.000_25, 0.000_5, 0.001_25];
        assert_eq!(info.timestamps.len(), expected.len());
        for (t, e) in info.timestamps.iter().zip(expected) {
            assert!((t - START_2020 - e).abs() < 1e-6, "{t} != start + {e}");
        }
        assert!((info.trigger_timestamp - START_2020 - 0.001).abs() < 1e-6);
        assert_eq!(info.analog_channels[0].values.len(), 4);
    }

    /// C3: a missing sample stays NaN in the Float64Array sent to JS.
    /// The frontend turns NaN into null (a gap) for the plotted channels.
    #[test]
    fn missing_sample_is_nan() {
        let info = build_info(parse(CFG_NO_FIXED_RATE, DAT_NO_FIXED_RATE));
        let values = &info.analog_channels[0].values;
        assert_eq!(values[..2], [100.0, 100.0]);
        assert!(values[2].is_nan());
        assert_eq!(values[3], 100.0);
    }

    /// H4: times are shown as the recorder wrote them, with microseconds,
    /// and the UTC offset only when the file has one.
    #[test]
    fn times_are_formatted_for_display() {
        let info = build_info(parse(CFG_NO_FIXED_RATE, DAT_NO_FIXED_RATE));
        assert_eq!(
            info.start_time,
            "2020-01-01 00:00:00.000000 (recorder time, UTC offset not in file)"
        );
        assert_eq!(
            info.trigger_time,
            "2020-01-01 00:00:00.001000 (recorder time, UTC offset not in file)"
        );

        let time = chrono::NaiveDate::from_ymd_opt(2021, 2, 17)
            .unwrap()
            .and_hms_nano_opt(17, 37, 12, 422_969_065)
            .unwrap();
        let offset = FixedOffset::west_opt(5 * 3600 + 30 * 60);
        assert_eq!(
            format_time(time, offset),
            "2021-02-17 17:37:12.422969065 UTC-05:30"
        );
    }

    // Tests with real recorder files, copied from the comtrade repository's
    // test fixtures (comtrade_rust/tests/fixtures/).

    /// A real binary (Float32) CFF file gives the same data as the library's
    /// own CFF parser. Before the C4 fix, every value was garbage.
    #[test]
    fn fixture_binary_cff_matches_the_library() {
        let cff = include_bytes!("../tests/fixtures/sample_float32.cff");
        let ours = parse_files(None, None, Some(cff.as_slice().into()), encoding_rs::UTF_8)
            .expect("parse");
        let library = ComtradeParserBuilder::new()
            .cff_file(std::io::Cursor::new(cff.to_vec()))
            .build()
            .parse()
            .expect("library parse");

        assert_eq!(ours.timestamps.len(), 301);
        assert_eq!(ours.timestamps, library.timestamps);
        for (a, b) in ours.analog_channels.iter().zip(&library.analog_channels) {
            assert_eq!(a.data, b.data);
        }
        for (a, b) in ours.status_channels.iter().zip(&library.status_channels) {
            assert_eq!(a.data, b.data);
        }

        // Nanosecond timestamps in the file are kept for display.
        let info = build_info(ours);
        assert_eq!(info.start_time, "2021-02-17 17:37:12.422969065 UTC+00:00");
        // Times are absolute, so measure from the first sample (within 1 µs).
        assert!((info.trigger_timestamp - info.timestamps[0] - 1.5).abs() < 1e-6);
    }

    /// A real 2013 ASCII file: the UTC offset (time_code -5h30) is shown, and
    /// the trigger is 32.5 ms after the start, with microsecond precision.
    #[test]
    fn fixture_2013_ascii_times() {
        let info = build_info(parse(
            include_str!("../tests/fixtures/sample_2013_ascii.cfg"),
            include_str!("../tests/fixtures/sample_2013_ascii.dat"),
        ));
        assert_eq!(info.start_time, "2011-01-12 05:55:30.750110 UTC-05:30");
        assert_eq!(info.trigger_time, "2011-01-12 05:55:30.782610 UTC-05:30");
        // Times are absolute, so measure from the first sample (within 1 µs).
        assert!((info.trigger_timestamp - info.timestamps[0] - 0.0325).abs() < 1e-6);
        assert_eq!(info.timestamps.len(), 40);
        assert!(info.errors.is_empty(), "errors: {:?}", info.errors);
    }

    /// Two sampling-rate sections (1000 Hz, then 100 Hz): each sample comes one
    /// period of its own section after the previous one (C2).
    #[test]
    fn fixture_multi_rate_timestamps() {
        let info = build_info(parse(
            include_str!("../tests/fixtures/multi_rate.cfg"),
            include_str!("../tests/fixtures/multi_rate.dat"),
        ));
        let expected = [0.0, 0.001, 0.011, 0.021];
        assert_eq!(info.timestamps.len(), expected.len());
        // Times are absolute: the start time (2020-01-01) plus each offset.
        for (t, e) in info.timestamps.iter().zip(expected) {
            assert!((t - START_2020 - e).abs() < 1e-6, "{t} != start + {e}");
        }
    }

    /// H6: duplicate channel indexes are reported as a conformance error.
    #[test]
    fn duplicate_channel_indexes_are_reported() {
        let cfg = CFG_NO_FIXED_RATE.replace("2,1A,1D", "3,2A,1D").replace(
            "1,VA,A,Bus1,V,1.0,0.0,0,-32767,32767,1,1,P\n",
            "1,VA,A,Bus1,V,1.0,0.0,0,-32767,32767,1,1,P\n1,VB,B,Bus1,V,1.0,0.0,0,-32767,32767,1,1,P\n",
        );
        let dat = "1,0,100,100,0\n2,250,100,100,0\n";
        let info = build_info(parse(&cfg, dat));
        assert_eq!(
            info.errors,
            vec!["The analog channel index 1 is used more than once."]
        );
        assert_eq!(
            duplicate_indexes([1, 2, 2, 2, 3, 1].into_iter()),
            BTreeSet::from([1, 2])
        );
    }

    /// One 50 Hz power cycle, in seconds.
    const PERIOD_50HZ: f64 = 0.02;

    /// Sample times for `n` samples at `rate_hz`.
    fn times(n: usize, rate_hz: f64) -> Vec<f64> {
        (0..n).map(|i| i as f64 / rate_hz).collect()
    }

    /// A 50 Hz sine wave: amplitude 100, dropping to 30 from sample `sag_from` on.
    fn sine(n: usize, rate_hz: f64, sag_from: usize) -> Vec<f64> {
        (0..n)
            .map(|i| {
                let amplitude = if i >= sag_from { 30.0 } else { 100.0 };
                amplitude * (2.0 * std::f64::consts::PI * 50.0 * i as f64 / rate_hz).sin()
            })
            .collect()
    }

    /// C3: a NaN before the sag must not hide the sag.
    #[test]
    fn sag_is_detected_after_a_missing_sample() {
        let mut values = vec![100.0; 300];
        values[10] = f64::NAN; // Missing sample in the "nominal" cycle.
        values[60] = f64::NAN; // Missing sample in the sliding part.
        for v in &mut values[150..] {
            *v = 10.0; // Deep sag.
        }
        let i = detect_sag(&values, &times(300, 1000.0), PERIOD_50HZ).expect("sag");
        assert!((150..170).contains(&i), "sag detected at {i}");
    }

    #[test]
    fn no_sag_on_steady_signal() {
        assert_eq!(
            detect_sag(&[100.0; 300], &times(300, 1000.0), PERIOD_50HZ),
            None
        );
        assert_eq!(detect_sag(&[], &[], PERIOD_50HZ), None);
        assert_eq!(
            detect_sag(&[f64::NAN; 100], &times(100, 1000.0), PERIOD_50HZ),
            None
        );
    }

    /// H1: at 10 kHz the old 50-sample window was a quarter cycle. Its RMS
    /// swings with the phase angle, so a healthy sine looked like a sag.
    #[test]
    fn no_false_sag_on_healthy_sine_at_high_sample_rate() {
        let (n, rate) = (10_000, 10_000.0); // 1 second, 200 samples per cycle.
        assert_eq!(
            detect_sag(&sine(n, rate, n), &times(n, rate), PERIOD_50HZ),
            None
        );
    }

    /// H1: a real sag is found within one cycle of its onset, at any sample rate.
    #[test]
    fn sag_is_detected_within_one_cycle() {
        for rate in [1_000.0, 4_000.0, 10_000.0] {
            let n = (0.3 * rate) as usize;
            let onset = (0.1 * rate) as usize; // Sag starts at 100 ms.
            let i = detect_sag(&sine(n, rate, onset), &times(n, rate), PERIOD_50HZ)
                .expect("sag should be detected");
            let samples_per_cycle = (rate * PERIOD_50HZ) as usize;
            assert!(
                (onset..onset + samples_per_cycle).contains(&i),
                "{rate} Hz: sag at sample {i}, onset {onset}"
            );
        }
    }

    /// A 1999 ASCII recording at 1 kHz and 50 Hz: a kV channel with a sag from
    /// 100 ms on, and a TRIP channel with normal state `trip_normal`.
    /// `trip(i)` gives the TRIP value of sample `i`.
    fn sag_recording(trip_normal: u8, trip: impl Fn(usize) -> u8) -> Comtrade {
        let n = 300;
        let cfg = format!(
            "STATION,DEV,1999\n2,1A,1D\n\
             1,VA,A,Bus1,kV,1.0,0.0,0,-32767,32767,1,1,P\n\
             1,TRIP,,Bus1,{trip_normal}\n50\n1\n1000,{n}\n\
             01/01/2020,00:00:00.000000\n01/01/2020,00:00:00.100000\nASCII\n1\n"
        );
        let values = sine(n, 1000.0, 100);
        let dat: String = (0..n)
            .map(|i| format!("{},{},{},{}\n", i + 1, i * 1000, values[i], trip(i)))
            .collect();
        parse(&cfg, &dat)
    }

    /// Reads the "Trip delay: X to Y ms" note.
    fn trip_delay_range(info: &ComtradeInfo) -> (f64, f64) {
        let note = info
            .analysis_notes
            .iter()
            .find(|n| n.starts_with("Trip delay:"))
            .expect("trip delay note");
        let words: Vec<&str> = note.split_whitespace().collect();
        (words[2].parse().unwrap(), words[4].parse().unwrap())
    }

    /// H2: an active-low trip contact (normal state 1) trips when it goes to 0.
    /// The old code took "value == 1" as a trip, and reported a trip right away.
    #[test]
    fn active_low_trip_is_detected_at_the_change() {
        // TRIP is 1 (normal) until sample 140, then 0: a trip at 140 ms.
        let info = build_info(sag_recording(1, |i| u8::from(i < 140)));
        assert!(
            info.analysis_notes
                .iter()
                .any(|n| n.contains("'TRIP' detected at 0.1400 s")),
            "notes: {:?}",
            info.analysis_notes
        );
        // The sag starts at 100 ms, so the true delay of 40 ms is in the range.
        let (min, max) = trip_delay_range(&info);
        assert!(min <= 40.0 && 40.0 <= max, "range {min} to {max}");
        assert!(max - min <= 20.0 + 1e-9, "range is at most one cycle");
    }

    /// H2: a trip that is already active before the sag is not a new trip.
    #[test]
    fn trip_active_from_the_start_is_not_a_trip() {
        let info = build_info(sag_recording(0, |_| 1));
        assert!(
            info.warnings.iter().any(|w| w.contains("No trip signal")),
            "warnings: {:?}",
            info.warnings
        );
    }

    /// H1: channels are picked by unit. Without a line frequency, sag
    /// detection is skipped with a warning.
    #[test]
    fn sag_detection_needs_a_line_frequency() {
        let mut comtrade = sag_recording(0, |i| u8::from(i >= 140));
        assert!(
            build_info(comtrade.clone())
                .analysis_notes
                .iter()
                .any(|n| n.contains("voltage sag"))
        );

        comtrade.line_frequency = 0.0;
        let info = build_info(comtrade);
        assert!(
            info.analysis_notes.is_empty(),
            "notes: {:?}",
            info.analysis_notes
        );
        assert!(
            info.warnings
                .iter()
                .any(|w| w.contains("line frequency is not set"))
        );
    }

    /// C1: bad input returns an error instead of panicking.
    #[test]
    fn invalid_input_returns_errors() {
        let none = parse_files(None, None, None, encoding_rs::UTF_8);
        assert!(matches!(
            none,
            Err(WasmComtradeError::InvalidFileCombination(_))
        ));

        let cff_without_cfg = parse_files(
            None,
            None,
            Some(b"--- file type: DAT ASCII ---\n1,0,1\n".as_slice().into()),
            encoding_rs::UTF_8,
        );
        assert!(matches!(
            cff_without_cfg,
            Err(WasmComtradeError::InvalidFileCombination(_))
        ));
    }

    #[test]
    fn test_split_cff() {
        let cff_data = b"--- file type: CFG ---\r\nCFG CONTENT\r\n--- file type: DAT ---\nDAT CONTENT\n--- file type: INF ---\nINF CONTENT\n--- file type: HDR ---\nHDR CONTENT";
        let sections = split_cff(cff_data);

        // Each section starts right after the header's line ending.
        assert_eq!(sections.cfg.unwrap(), b"CFG CONTENT\r\n");
        assert_eq!(sections.dat.unwrap(), b"DAT CONTENT\n");
        assert_eq!(sections.inf.unwrap(), b"INF CONTENT\n");
        assert_eq!(sections.hdr.unwrap(), b"HDR CONTENT");
    }

    /// C4: a binary DAT section in a CFF file must not be shifted by the
    /// header's line ending. Before the fix, every value was garbage.
    #[test]
    fn binary_cff_values_are_correct() {
        let mut cff = b"--- file type: CFG ---\r\n\
            STATION,DEV,2013\r\n\
            2,1A,1D\r\n\
            1,VA,A,Bus1,V,1.0,0.0,0,-32767,32767,1,1,P\r\n\
            1,TRIP,,Bus1,0\r\n\
            50\r\n\
            1\r\n\
            1000,3\r\n\
            01/01/2020,00:00:00.000000\r\n\
            01/01/2020,00:00:00.000000\r\n\
            FLOAT32\r\n\
            1\r\n\
            0,0\r\n\
            0,0\r\n\
            --- file type: DAT FLOAT32: 42 ---\r\n"
            .to_vec();

        // Each record: sample number (u32), timestamp (u32), VA (f32), status bits (u16).
        let expected = [1.5_f32, -2.25, 3.0];
        for (i, value) in expected.iter().enumerate() {
            cff.extend((i as u32 + 1).to_le_bytes());
            cff.extend((i as u32 * 1000).to_le_bytes());
            cff.extend(value.to_le_bytes());
            cff.extend(0_u16.to_le_bytes());
        }
        cff.extend(b"\r\n");

        let comtrade =
            parse_files(None, None, Some(cff.into()), encoding_rs::UTF_8).expect("parse");
        assert_eq!(comtrade.analog_channels[0].data, vec![1.5, -2.25, 3.0]);
    }
}
