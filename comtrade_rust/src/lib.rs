// comtrade_rust/src/lib.rs
// This file is the main entry point for the Rust code that is compiled to WebAssembly.
// This file exists to parse COMTRADE files and return the information to the Svelte frontend.
// RELEVANT FILES: app/src/routes/info/+page.svelte, app/src/routes/waveform/+page.svelte, app/src/lib/components/AnalogWaveform.svelte

use comtrade::{Comtrade, ComtradeParserBuilder, DataFormat, StatusChannel};
use encoding_rs::Encoding;
use regex::bytes::Regex as BytesRegex;
use serde::Serialize;
use wasm_bindgen::prelude::*;

pub const GIT_HASH: &str = env!("GIT_HASH");

/// Number of samples in the sliding RMS window used for voltage sag detection.
const SAG_WINDOW: usize = 50;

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

/// The comtrade library marks a missing sample as `f64::NAN`.
/// We turn it into `None`, which becomes `null` in JavaScript.
/// uPlot draws `null` as a gap, so the engineer can see where data is missing.
fn nan_to_none(value: f64) -> Option<f64> {
    if value.is_nan() { None } else { Some(value) }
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
    /// The waveform data for this channel. `None` (null in JS) marks a missing sample.
    pub values: Vec<Option<f64>>,
    /// The primary scaled waveform data. `None` (null in JS) marks a missing sample.
    pub primary_values: Vec<Option<f64>>,
    /// The secondary scaled waveform data. `None` (null in JS) marks a missing sample.
    pub secondary_values: Vec<Option<f64>>,
    /// The scaling mode (e.g., "Primary", "Secondary").
    pub scaling_mode: String,
    /// The primary factor.
    pub primary_factor: f64,
    /// The secondary factor.
    pub secondary_factor: f64,
    /// The skew offset in microseconds.
    pub skew: f64,
    /// Skew-adjusted absolute sample times for this channel (see `ComtradeInfo::timestamps`).
    pub skew_timestamps: Vec<f64>,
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

    /// Human-readable start timestamp of the recording as produced by the
    /// underlying COMTRADE library. Typically an ISO-like string.
    pub start_time: String,

    /// Human-readable trigger timestamp of the recorded event. Useful for UI
    /// display and understanding the event relative to the recording.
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
    let info = build_info(&comtrade);

    // Serialize `None` as `null` (the default is `undefined`), so missing
    // samples are explicit gaps in the JS arrays.
    let serializer = serde_wasm_bindgen::Serializer::new().serialize_missing_as_null(true);
    info.serialize(&serializer)
        .map_err(|e| WasmComtradeError::SerializationError(e.to_string()))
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

/// Looks for a voltage sag: the sliding-window RMS dropping below 80% of the
/// RMS of the first window (taken as the pre-fault, nominal level).
///
/// Missing samples (NaN) are skipped. Without that, one NaN would make the
/// running sum NaN forever, and every later sag would be silently missed.
///
/// Returns the index of the sample where the sag was detected.
fn detect_sag(values: &[f64]) -> Option<usize> {
    let window = SAG_WINDOW.min(values.len());

    // Running sum of squares and number of valid (non-NaN) samples in the window.
    let mut sum_sq = 0.0;
    let mut count = 0usize;
    for &v in &values[..window] {
        if !v.is_nan() {
            sum_sq += v * v;
            count += 1;
        }
    }
    if count == 0 {
        return None;
    }
    let sag_threshold = (sum_sq / count as f64).sqrt() * 0.8;

    // Slide the window one sample at a time: add the new sample, drop the oldest.
    for i in window..values.len() {
        let (new, old) = (values[i], values[i - window]);
        if !new.is_nan() {
            sum_sq += new * new;
            count += 1;
        }
        if !old.is_nan() {
            sum_sq -= old * old;
            count -= 1; // `old` was counted when it entered the window.
        }
        // Floating-point rounding can push the sum slightly below zero.
        sum_sq = sum_sq.max(0.0);

        if count > 0 && (sum_sq / count as f64).sqrt() < sag_threshold {
            return Some(i);
        }
    }
    None
}

/// Builds the result sent to the frontend: channel data, timestamps and
/// simple automated analysis. Never panics: every lookup uses `get` or `zip`.
fn build_info(comtrade: &Comtrade) -> ComtradeInfo {
    // Sample times from the library, in seconds since the first sample. The
    // library uses the sampling rates, or the DAT timestamps when there is no
    // fixed rate, and applies the timestamp multiplier. One entry per sample.
    // The analysis below works on these relative times, so the notes give
    // seconds from the recording start.
    let timestamps = &comtrade.timestamps;

    // The graphs get absolute times: the start time plus each relative time.
    let start = start_time_seconds(comtrade);
    let absolute_timestamps: Vec<f64> = timestamps.iter().map(|t| start + t).collect();

    let analog_channels: Vec<SerializableAnalogChannel> = comtrade
        .analog_channels
        .iter()
        .map(|ch| {
            let n = ch.data.len();
            SerializableAnalogChannel {
                index: ch.config.index.get() as u32,
                name: ch.config.name.clone(),
                units: ch.config.units.clone(),
                min_value: ch.config.min_value,
                max_value: ch.config.max_value,
                multiplier: ch.config.multiplier,
                offset_adder: ch.config.offset_adder,
                phase: ch.config.phase.clone(),
                circuit_component_being_monitored: ch
                    .config
                    .circuit_component_being_monitored
                    .clone(),
                values: ch.data.iter().copied().map(nan_to_none).collect(),
                primary_values: (0..n)
                    .map(|i| ch.primary_value(i).and_then(nan_to_none))
                    .collect(),
                secondary_values: (0..n)
                    .map(|i| ch.secondary_value(i).and_then(nan_to_none))
                    .collect(),
                scaling_mode: match ch.config.scaling_mode {
                    comtrade::AnalogScalingMode::Primary => "Primary".to_string(),
                    comtrade::AnalogScalingMode::Secondary => "Secondary".to_string(),
                },
                primary_factor: ch.config.primary_factor,
                secondary_factor: ch.config.secondary_factor,
                skew: ch.config.skew,
                skew_timestamps: (0..n)
                    .filter_map(|i| ch.timestamp_at(i, &absolute_timestamps))
                    .collect(),
            }
        })
        .collect();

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

    // Detect voltage sag on the first voltage channel that shows one.
    let mut sag_time = None;
    for ch in &comtrade.analog_channels {
        let name = ch.config.name.to_lowercase();
        let units = ch.config.units.to_lowercase();
        if !(name.contains("v") || units == "v" || units == "kv") {
            continue;
        }
        if let Some(&t) = detect_sag(&ch.data).and_then(|i| timestamps.get(i)) {
            analysis_notes.push(format!(
                "Possible voltage sag detected on channel '{}' at {:.4} s after recording start.",
                ch.config.name, t
            ));
            sag_time = Some(t);
            break;
        }
    }

    // After a sag, look for the first trip signal (value 1) on a "trip" channel.
    if let Some(sag_time) = sag_time {
        let trip_time = comtrade
            .status_channels
            .iter()
            .filter(|ch| ch.config.name.to_lowercase().contains("trip"))
            .find_map(|ch| {
                ch.data
                    .iter()
                    .zip(timestamps)
                    .find(|&(&value, &t)| value == 1 && t > sag_time)
                    .map(|(_, &t)| t)
            });

        match trip_time {
            Some(trip_time) => {
                analysis_notes.push(format!(
                    "Relay trip signal detected at {:.4} s after recording start.",
                    trip_time
                ));
                analysis_notes.push(format!(
                    "Trip delay: {:.2} ms. Check if this is within acceptable limits.",
                    (trip_time - sag_time) * 1000.0
                ));
            }
            None => warnings.push("No trip signal detected after the voltage sag.".to_string()),
        }
    }

    ComtradeInfo {
        station: comtrade.station_name.clone(),
        recording_device_id: comtrade.recording_device_id.clone(),
        start_time: comtrade.start_time.to_string(),
        trigger_time: comtrade.trigger_time.to_string(),
        data_format: data_format_to_str(&comtrade.data_format).to_string(),
        frequency: comtrade.line_frequency,
        analog_channels,
        digital_channels,
        timestamps: absolute_timestamps,
        warnings,
        errors,
        analysis_notes,
        trigger_timestamp: start + trigger_offset_seconds(comtrade),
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
        let info = build_info(&parse(CFG_NO_FIXED_RATE, DAT_NO_FIXED_RATE));
        let expected = [0.0, 0.000_25, 0.000_5, 0.001_25];
        assert_eq!(info.timestamps.len(), expected.len());
        for (t, e) in info.timestamps.iter().zip(expected) {
            assert!((t - START_2020 - e).abs() < 1e-6, "{t} != start + {e}");
        }
        assert!((info.trigger_timestamp - START_2020 - 0.001).abs() < 1e-6);
        assert_eq!(info.analog_channels[0].skew_timestamps.len(), 4);
    }

    /// C3: a missing sample is sent as `None` (null in JS), not as NaN.
    #[test]
    fn missing_sample_is_none() {
        let info = build_info(&parse(CFG_NO_FIXED_RATE, DAT_NO_FIXED_RATE));
        let ch = &info.analog_channels[0];
        assert_eq!(ch.values, vec![Some(100.0), Some(100.0), None, Some(100.0)]);
        assert_eq!(ch.primary_values[2], None);
        assert_eq!(ch.secondary_values[2], None);
    }

    /// C3: a NaN before the sag must not hide the sag.
    #[test]
    fn sag_is_detected_after_a_missing_sample() {
        let mut values = vec![100.0; 300];
        values[10] = f64::NAN; // Missing sample in the "nominal" window.
        values[60] = f64::NAN; // Missing sample in the sliding part.
        for v in &mut values[150..] {
            *v = 10.0; // Deep sag.
        }
        let i = detect_sag(&values).expect("sag should be detected");
        assert!((150..200).contains(&i), "sag detected at {i}");
    }

    #[test]
    fn no_sag_on_steady_signal() {
        assert_eq!(detect_sag(&[100.0; 300]), None);
        assert_eq!(detect_sag(&[]), None);
        assert_eq!(detect_sag(&[f64::NAN; 100]), None);
    }

    /// C1: bad input returns an error instead of panicking.
    #[test]
    fn invalid_input_returns_errors() {
        let none = parse_files(None, None, None, encoding_rs::UTF_8);
        assert!(matches!(none, Err(WasmComtradeError::InvalidFileCombination(_))));

        let cff_without_cfg = parse_files(
            None,
            None,
            Some(b"--- file type: DAT ASCII ---\n1,0,1\n".as_slice().into()),
            encoding_rs::UTF_8,
        );
        assert!(matches!(cff_without_cfg, Err(WasmComtradeError::InvalidFileCombination(_))));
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

        let comtrade = parse_files(None, None, Some(cff.into()), encoding_rs::UTF_8).expect("parse");
        assert_eq!(comtrade.analog_channels[0].data, vec![1.5, -2.25, 3.0]);
    }
}
