use weiwan_playback::Converter;

#[test]
fn packet_boundaries_and_filter_tail_preserve_duration() {
    for input_rate in [44100, 48000, 96000] {
        for frames in [1usize, 11, 511, 512, 513, input_rate as usize + 13] {
            let mut converter = Converter::new(input_rate, 1, 48000, 2).unwrap();
            let input = vec![0.25; frames];
            let mut output = Vec::new();
            for piece in input.chunks(317) {
                output.extend(converter.convert(piece).unwrap());
            }
            output.extend(converter.finish().unwrap());
            assert_eq!(
                output.len() / 2,
                (frames as f64 * 48000.0 / input_rate as f64).round() as usize
            );
            assert!(
                output
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .all(|lr| lr[0].is_finite() && lr[0] == lr[1])
            );
            if frames > 2048 {
                assert!((output[2048] - 0.25).abs() < 0.0001);
            }
        }
    }
}

#[test]
fn stereo_to_mono_and_surround_endpoints() {
    let mut mono = Converter::new(48000, 2, 48000, 1).unwrap();
    assert_eq!(mono.convert(&[0.4, -0.2]).unwrap(), [0.1]);
    let mut surround = Converter::new(48000, 2, 48000, 6).unwrap();
    assert_eq!(
        surround.convert(&[0.4, -0.2]).unwrap(),
        [0.4, -0.2, 0.0, 0.0, 0.0, 0.0]
    );
    assert!(surround.convert(&[0.4]).is_err());
}
