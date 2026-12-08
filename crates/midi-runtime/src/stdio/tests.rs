use super::*;
use crate::ClockCmd;
use std::sync::mpsc::Receiver;
fn handle() -> (PedalHandle, Receiver<ClockCmd>) {
    let (dispatcher, rx) = crate::pedal::fixture();
    (
        PedalHandle {
            dispatcher,
            controller: Default::default(),
        },
        rx,
    )
}
fn stream_with(handle: &PedalHandle, input: &str) -> Vec<serde_json::Value> {
    let mut output = Vec::new();
    run(handle, &mut std::io::Cursor::new(input), &mut output);
    String::from_utf8(output)
        .unwrap()
        .lines()
        .map(|s| serde_json::from_str(s).unwrap())
        .collect()
}
fn stream(input: &str) -> (Vec<serde_json::Value>, Receiver<ClockCmd>) {
    let (d, rx) = handle();
    let mut output = Vec::new();
    run(&d, &mut std::io::Cursor::new(input), &mut output);
    (
        String::from_utf8(output)
            .unwrap()
            .lines()
            .map(|s| serde_json::from_str(s).unwrap())
            .collect(),
        rx,
    )
}
#[test]
fn pedal_stdio_terminal_input_error_stops_after_one_report() {
    struct Broken;
    impl std::io::Read for Broken {
        fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
            Err(std::io::Error::other("broken input"))
        }
    }
    impl std::io::BufRead for Broken {
        fn fill_buf(&mut self) -> std::io::Result<&[u8]> {
            Err(std::io::Error::other("broken input"))
        }
        fn consume(&mut self, _: usize) {}
    }
    let (d, _) = handle();
    let mut output = Vec::new();
    run(&d, &mut Broken, &mut output);
    let lines = String::from_utf8(output).unwrap();
    assert_eq!(lines.lines().count(), 1);
    assert!(lines.contains("broken input"));
}
#[test]
fn pedal_stdio_status_duplicate_id_and_disabled_trigger_never_send() {
    let (result, rx) = stream(concat!(
        "{\"id\":\"s\",\"command\":\"status\"}\n",
        "{\"id\":\"s\",\"command\":\"status\"}\n",
        "{\"id\":\"t\",\"command\":\"trigger\",\"action\":\"effect-next\",\"output_revision\":1,\"generation\":7}\n"
    ));
    assert_eq!(result.len(), 3);
    assert_eq!(result[0]["output"]["generation"], 7);
    assert!(result[1]["error"].as_str().unwrap().contains("Duplicate"));
    assert_eq!(result[2]["pedal"]["outcome"], "refused");
    assert!(rx.try_recv().is_err());
}
#[test]
fn pedal_stdio_rejects_missing_target_unknown_action_and_extra_fields() {
    for input in [
        r#"{"id":"x","command":"trigger","action":"effect-next","output_revision":1}"#,
        r#"{"id":"x","command":"trigger","action":"loop-erase","output_revision":1,"generation":7}"#,
        r#"{"id":"x","command":"status","extra":true}"#,
    ] {
        let (result, rx) = stream(input);
        assert!(!result[0]["error"].is_null(), "{input}: {result:?}");
        assert!(rx.try_recv().is_err());
    }
}
#[test]
fn pedal_stdio_oversized_line_is_drained_and_next_command_survives() {
    let input = "x".repeat(4097) + "\n" + r#"{"id":"s","command":"status"}"#;
    let (result, rx) = stream(&input);
    assert_eq!(result.len(), 2);
    assert!(result[0]["error"].as_str().unwrap().contains("4096"));
    assert_eq!(result[1]["id"], "s");
    assert!(rx.try_recv().is_err());
}
#[test]
fn pedal_stdio_invalid_json_and_generation_and_id_lengths_refuse() {
    for input in ["oops".to_owned(), r#"{"id":"","command":"status"}"#.to_owned(),
            serde_json::json!({"id":"x".repeat(129),"command":"status"}).to_string(),
            r#"{"id":"x","command":"trigger","action":"effect-next","output_revision":1,"generation":-1}"#.to_owned()] {
            let (result,rx)=stream(&input);assert!(!result[0]["error"].is_null());assert!(rx.try_recv().is_err());
        }
}
#[test]
fn pedal_stdio_triggers_by_id_names_unknown_ids_and_reports_routes() {
    let (handle, rx) = handle();
    let mut actions = ringdown_model::Profile::seed().actions;
    let next = actions
        .iter_mut()
        .find(|a| a.id.as_str() == "effect-next")
        .unwrap();
    *next.binding_mut().unwrap() = ringdown_model::Binding {
        enabled: true,
        number: 67,
        ..Default::default()
    };
    handle.set_actions(&actions);
    let worker = std::thread::spawn(move || {
        let ClockCmd::Pedal(mut request) = rx.recv().unwrap() else {
            panic!("expected pedal")
        };
        assert_eq!(request.messages, [vec![0xb0, 67, 127]]);
        request.report.accepted_messages = 1;
        request.finish(Outcome::Accepted, "fixture");
        rx
    });
    let result = stream_with(
        &handle,
        concat!(
            "{\"id\":\"u\",\"command\":\"trigger\",\"action\":\"loop-erase\",\"output_revision\":1,\"generation\":7}\n",
            "{\"id\":\"u\",\"command\":\"trigger\",\"action\":\"effect-next\",\"output_revision\":1,\"generation\":7}\n",
            "{\"id\":\"s\",\"command\":\"status\"}\n",
        ),
    );
    assert_eq!(
        result[0]["error"],
        "Unknown action `loop-erase`; nothing sent"
    );
    // The refused unknown id did not consume the request id.
    assert_eq!(result[1]["pedal"]["action"], "effect-next");
    assert_eq!(result[1]["pedal"]["outcome"], "accepted");
    assert_eq!(result[2]["routes"][0]["route"], "pedal");
    assert_eq!(result[2]["routes"][0]["phase"], "ready");
    assert_eq!(result[2]["armed"], false);
    assert_eq!(result[2]["actions"][4]["id"], "effect-next");
    let rx = worker.join().unwrap();
    assert!(rx.try_recv().is_err());
}
