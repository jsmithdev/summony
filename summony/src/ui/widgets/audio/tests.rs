use super::core::{AudioState, SourceInfo, parse_mutes, parse_status};
use super::rows::{detail, sort_sources};

/// A trimmed sample of real `wpctl status` output (PipeWire 1.6.12):
/// the audio `Sources:` section with one default source, plus the
/// (empty) video `Sources:` section that must be ignored.
const WPCTL_STATUS: &str = "\
PipeWire 'pipewire-0' [1.6.12, jamie@homie, cookie:2410220707]
 └─ Clients:
        33. WirePlumber                         [1.6.12, jamie@homie, pid:2080]

Audio
 ├─ Devices:
 │      44. Navi 31 HDMI/DP Audio               [alsa]
 │      45. USB Audio                           [alsa]
 │
 ├─ Sinks:
 │      54. USB Audio S/PDIF Output             [vol: 0.58]
 │  *   61. Navi 31 HDMI/DP Audio Digital Stereo (HDMI 2) [Odyssey Ark] [vol: 0.70]
 │
 ├─ Sources:
 │      57. USB Audio Line Input                [vol: 1.00]
 │  *   58. USB Audio Microphone                [vol: 0.85]
 │
 ├─ Filters:
 │
 └─ Streams:

Video
 ├─ Devices:
 │
 ├─ Sinks:
 │
 ├─ Sources:
 │
 ├─ Filters:
 │
 └─ Streams:
";

#[test]
fn parse_status_reads_sources() {
    let sources = parse_status(WPCTL_STATUS);
    assert_eq!(
        sources,
        vec![
            (57, "USB Audio Line Input".to_string(), 1.0, false),
            (58, "USB Audio Microphone".to_string(), 0.85, true),
        ]
    );
}

#[test]
fn parse_status_ignores_sinks_and_video() {
    // Sinks (including the default sink's `*`) and the video section's
    // sources must not leak into the audio source list.
    let sources = parse_status(WPCTL_STATUS);
    assert!(sources.iter().all(|(id, _, _, _)| *id == 57 || *id == 58));
}

#[test]
fn parse_status_rejects_garbage() {
    assert!(parse_status("").is_empty());
    assert!(parse_status("no tree here\n").is_empty());
    // An entry without a volume tag is skipped.
    let raw = "Audio\n ├─ Sources:\n │      57. No Volume Tag\n ├─ Filters:\n";
    assert!(parse_status(raw).is_empty());
}

/// A trimmed sample of real `pactl list sources` output.
const PACTL_SOURCES: &str = "\
Source #54
\tState: SUSPENDED
\tName: alsa_output.usb-Generic_USB_Audio-00.HiFi__SPDIF__sink.monitor
\tDescription: Monitor of USB Audio S/PDIF Output
\tMute: no
\tVolume: front-left: 65536 / 100% / 0.00 dB,   front-right: 65536 / 100% / 0.00 dB
Source #57
\tState: RUNNING
\tName: alsa_input.usb-Generic_USB_Audio-00.HiFi__Line__source
\tMute: yes
\tVolume: front-left: 65536 / 100% / 0.00 dB,   front-right: 65536 / 100% / 0.00 dB
Source #58
\tState: SUSPENDED
\tName: alsa_input.usb-Generic_USB_Audio-00.HiFi__Mic__source
\tMute: no
\tVolume: front-left: 65536 / 100% / 0.00 dB,   front-right: 65536 / 100% / 0.00 dB
";

#[test]
fn parse_mutes_reads_per_source() {
    let mutes = parse_mutes(PACTL_SOURCES);
    assert_eq!(mutes.get(&54), Some(&false));
    assert_eq!(mutes.get(&57), Some(&true));
    assert_eq!(mutes.get(&58), Some(&false));
}

#[test]
fn parse_mutes_rejects_garbage() {
    assert!(parse_mutes("").is_empty());
    // A `Mute:` line before any `Source #` header is dropped.
    assert!(parse_mutes("Mute: yes\n").is_empty());
}

#[test]
fn read_state_merges_mutes_by_id() {
    // The merge logic lives in `read_state` (async, needs the CLIs);
    // here we pin the join of the two parsed halves it performs.
    let status = parse_status(WPCTL_STATUS);
    let mutes = parse_mutes(PACTL_SOURCES);
    let sources: Vec<SourceInfo> = status
        .into_iter()
        .map(|(id, name, volume, is_default)| SourceInfo {
            id,
            name,
            volume,
            muted: mutes.get(&id).copied().unwrap_or(false),
            is_default,
        })
        .collect();
    let state = AudioState { sources };
    let line = state.sources.iter().find(|s| s.id == 57).unwrap();
    assert!(line.muted);
    let mic = state.sources.iter().find(|s| s.id == 58).unwrap();
    assert!(!mic.muted);
    assert!(mic.is_default);
}

#[test]
fn source_sorting_puts_default_first_then_name() {
    let mut sources = vec![
        SourceInfo {
            id: 1,
            name: "Zeta Mic".into(),
            volume: 1.0,
            muted: false,
            is_default: false,
        },
        SourceInfo {
            id: 2,
            name: "Alpha Mic".into(),
            volume: 1.0,
            muted: false,
            is_default: true,
        },
        SourceInfo {
            id: 3,
            name: "Beta Mic".into(),
            volume: 1.0,
            muted: false,
            is_default: false,
        },
    ];
    sort_sources(&mut sources);
    let names: Vec<&str> = sources.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, vec!["Alpha Mic", "Beta Mic", "Zeta Mic"]);
}

#[test]
fn detail_prefers_default_then_mute_then_volume() {
    let mut src = SourceInfo {
        id: 1,
        name: "Mic".into(),
        volume: 0.72,
        muted: false,
        is_default: false,
    };
    assert_eq!(detail(&src), "Volume 72%");
    src.muted = true;
    assert_eq!(detail(&src), "Muted");
    src.is_default = true;
    assert_eq!(detail(&src), "Default");
}
