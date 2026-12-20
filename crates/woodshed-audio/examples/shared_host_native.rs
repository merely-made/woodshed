use audio_runtime::{AudioHost, MountNeeds, RuntimeConfig, available_audio_devices};
use firewheel::{FirewheelConfig, Volume, nodes::beep_test::BeepTestNode};
use std::time::{Duration, Instant};
use woodshed_audio::{OutputRuntime, SequencerPattern, Subdivision};

type Res<T> = Result<T, Box<dyn std::error::Error>>;

const FRAME: Duration = Duration::from_millis(10);

fn config() -> RuntimeConfig {
    RuntimeConfig {
        graph: FirewheelConfig::default(),
        ..Default::default()
    }
}

fn default_output() -> String {
    available_audio_devices()
        .outputs
        .into_iter()
        .find(|d| d.is_default)
        .map_or_else(|| "no default output".into(), |d| d.name)
}

fn mount_tone(host: &AudioHost) -> Res<audio_runtime::AudioMount> {
    let tone = host.mount("tone", MountNeeds::default())?;
    tone.with(|m| -> Res<()> {
        let node = m.add_node(
            BeepTestNode {
                freq_hz: 220.0,
                volume: Volume::Linear(0.08),
            },
            None,
        )?;
        m.connect(node, m.output(), &[(0, 0), (0, 1)])?;
        Ok(())
    })??;
    Ok(tone)
}

fn mount_woodshed(host: &AudioHost) -> Res<OutputRuntime> {
    let mut woodshed = OutputRuntime::mount(host)?;
    woodshed.start_click_pattern(SequencerPattern::metronome(
        100.0,
        Default::default(),
        Subdivision::QUARTER,
    ))?;
    Ok(woodshed)
}

fn run(host: &AudioHost, woodshed: Option<&mut OutputRuntime>, span: Duration) -> Res<bool> {
    let mut woodshed = woodshed;
    let end = Instant::now() + span;
    while Instant::now() < end {
        if let Some(w) = woodshed.as_deref_mut() {
            w.service()?;
        }
        let health = host.service()?;
        for message in &health.messages {
            println!("  device message: {message}");
        }
        if !health.all_ok() {
            println!("  stream stopped (output_ok={})", health.output_ok);
            return Ok(false);
        }
        std::thread::sleep(FRAME);
    }
    Ok(true)
}

fn main() -> Res<()> {
    let unplug = !std::env::args().any(|a| a == "--no-unplug");
    let host = AudioHost::open(config())?;
    println!(
        "Opened 1 native stream at {} Hz on \"{}\".",
        host.sample_rate().unwrap_or(0),
        default_output()
    );
    let tone = mount_tone(&host)?;
    let mut woodshed = mount_woodshed(&host)?;

    println!("Phase 1: click and tone together (6 s).");
    if !run(&host, Some(&mut woodshed), Duration::from_secs(6))? {
        return Err("stream stopped in phase 1".into());
    }
    println!("Phase 2: Woodshed unmounted. Tone only (4 s).");
    drop(woodshed);
    if !run(&host, None, Duration::from_secs(4))? {
        return Err("stream stopped in phase 2".into());
    }
    println!("Phase 3: Woodshed remounted. Click and tone (4 s).");
    let mut woodshed = mount_woodshed(&host)?;
    if !run(&host, Some(&mut woodshed), Duration::from_secs(4))? {
        return Err("stream stopped in phase 3".into());
    }
    println!(
        "Mounts on the one stream: {:?}",
        host.mount_labels()
            .into_iter()
            .map(|(_, l)| l)
            .collect::<Vec<_>>()
    );
    if !unplug {
        println!("PASS (shared stream only).");
        return Ok(());
    }

    println!("Phase 4: unplug or disable the output device now (waiting up to 60 s).");
    if run(&host, Some(&mut woodshed), Duration::from_secs(60))? {
        return Err(
            "no device loss reported within 60 s. Note whether the sound \
             moved to another output (the system rerouted the stream) or went silent"
                .into(),
        );
    }
    drop(woodshed);
    drop(tone);
    let lost = Instant::now();
    let reopened = loop {
        if lost.elapsed() > Duration::from_secs(30) {
            break false;
        }
        std::thread::sleep(Duration::from_secs(1));
        match host.reopen(config()) {
            Ok(()) => break true,
            Err(error) => println!("  reopen failed: {error}"),
        }
    };
    if !reopened {
        return Err("host did not reopen within 30 s".into());
    }
    println!(
        "Reopened at {} Hz on \"{}\" after {:.1} s. Click and tone (5 s).",
        host.sample_rate().unwrap_or(0),
        default_output(),
        lost.elapsed().as_secs_f32()
    );
    let _tone = mount_tone(&host)?;
    let mut woodshed = mount_woodshed(&host)?;
    if !run(&host, Some(&mut woodshed), Duration::from_secs(5))? {
        return Err("stream stopped after reopen".into());
    }
    println!("PASS.");
    Ok(())
}
