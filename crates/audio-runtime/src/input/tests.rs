use super::*;

#[test]
fn integer_conversion_preserves_frames_as_callback_sizes_change() {
    let stereo = [i16::MIN, 0];
    let ordinary = stereo.repeat(1024);
    let oversized = stereo.repeat(8192);
    let mut batches = Vec::new();
    let mut storage = Vec::new();
    {
        let mut receive = converted_frames(
            |samples: &[f32], channels| {
                assert_eq!(channels, 2);
                let (frames, tail) = samples.as_chunks::<2>();
                assert!(tail.is_empty());
                assert!(frames.iter().all(|frame| *frame == [-1.0, 0.0]));
                batches.push(samples.len() / 2);
                storage.push(samples.as_ptr());
            },
            2,
        );
        receive(&stereo);
        receive(&ordinary);
        receive(&oversized);
    }
    assert_eq!(batches[..2], [1, 1024]);
    assert_eq!(batches[2..].iter().sum::<usize>(), 8192);
    assert!(batches.len() > 3);
    assert!(storage.windows(2).all(|pair| pair[0] == pair[1]));

    converted_frames(|samples: &[f32], _| assert_eq!(samples, &[0.0]), 1)(&[128_u8]);
}

#[test]
fn float_input_is_borrowed_unchanged() {
    let device = [-1.0_f32, 0.25];
    float_frames(
        |samples, channels| {
            assert_eq!(channels, 2);
            assert!(std::ptr::eq(samples, &device[..]));
        },
        2,
    )(&device);
}

#[test]
fn invalid_id_uses_default_without_looking_up_devices() {
    let selected = resolve_input_id(Some("bad id"), |_| panic!("unexpected lookup"), || Some(42));
    assert_eq!(selected, Some(42));
}

#[test]
fn errors_identify_the_failed_operation() {
    for (error, message) in [
        (InputError::NoDevice, "no audio input device available"),
        (InputError::Config("busy".into()), "stream config: busy"),
        (
            InputError::UnsupportedFormat("other".into()),
            "audio device sample format other is not supported",
        ),
        (InputError::Build("busy".into()), "stream build: busy"),
        (InputError::Play("busy".into()), "stream play: busy"),
    ] {
        assert_eq!(error.to_string(), message);
    }
}
