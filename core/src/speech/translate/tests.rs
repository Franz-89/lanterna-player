use std::sync::Mutex;

use super::*;
use crate::speech::http::test_server::{ok_json, serve_once};

fn s(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| s.to_string()).collect()
}

#[test]
fn urls() {
    assert_eq!(
        chat_url("http://127.0.0.1:8081"),
        "http://127.0.0.1:8081/v1/chat/completions"
    );
    assert_eq!(
        chat_url("http://127.0.0.1:8081/v1/"),
        "http://127.0.0.1:8081/v1/chat/completions"
    );
}

#[test]
fn prompt_has_rules_context_and_numbered_lines() {
    let p = build_prompt(
        &s(&["Before one", "Before\ntwo"]),
        &s(&["Hello", "Two\nlines"]),
        "Italian",
        "subtitle lines",
    );
    assert!(p.starts_with("Translate these numbered subtitle lines into Italian."));
    assert!(p.contains("exactly 2 lines"));
    assert!(p.contains("Context (do not translate):\n> Before one\n> Before / two\n"));
    assert!(p.ends_with("Lines to translate:\n1. Hello\n2. Two / lines\n"));
    assert!(
        !build_prompt(&[], &s(&["x"]), "French", "subtitle lines")
            .contains("Context (do not translate)")
    );
}

#[test]
fn the_subtitle_prompt_is_unchanged() {
    let p = build_prompt(
        &s(&["Before"]),
        &s(&["Hello", "Bye"]),
        "Italian",
        "subtitle lines",
    );
    assert_eq!(
        p,
        "Translate these numbered subtitle lines into Italian.\n\
         Rules:\n\
         - Reply with exactly 2 lines, numbered like the input (\"1. text\"), same numbers, same order.\n\
         - Translate only. No explanations, no notes, no quotation marks added.\n\
         - Keep the \" / \" separators inside a line where they are.\n\
         - Lines under \"Context\" are earlier lines, only to help you understand. Do not translate or repeat them.\n\
         \nContext (do not translate):\n\
         > Before\n\
         \nLines to translate:\n\
         1. Hello\n\
         2. Bye\n"
    );
}

#[test]
fn parses_a_good_answer_and_restores_line_breaks() {
    let got = parse_batch("1. Ciao\n2. Due / righe\n3) Tre", 3).unwrap();
    assert_eq!(got, ["Ciao", "Due\nrighe", "Tre"]);
}

#[test]
fn tolerates_preamble_fences_blank_lines_and_wrapped_lines() {
    let got = parse_batch("Here you go:\n```\n1. Uno\n\n2: Due\ncontinua\n```", 2).unwrap();
    assert_eq!(got, ["Uno", "Due\ncontinua"]);
}

#[test]
fn a_separator_with_nothing_beside_it_is_dropped() {
    let got = parse_batch("1. Uno /\n2. / Due\n3. Tre / quattro /\n4. 1/2", 4).unwrap();
    assert_eq!(got, ["Uno", "Due", "Tre\nquattro", "1/2"]);
    assert_eq!(parse_batch("Ciao /", 1).unwrap(), ["Ciao"]);
    assert!(matches!(
        parse_batch("1. a\n2. /", 2),
        Err(SpeechError::BadBatch(_))
    ));
}

#[test]
fn a_single_line_may_come_back_unnumbered() {
    assert_eq!(parse_batch("Ciao a tutti", 1).unwrap(), ["Ciao a tutti"]);
    assert!(matches!(
        parse_batch("Ciao a tutti", 2),
        Err(SpeechError::BadBatch(_))
    ));
}

#[test]
fn broken_answers_are_bad_batches() {
    for (answer, n) in [
        ("1. a\n2. b", 3),
        ("1. a\n2. b\n3. c", 2),
        ("1. a\n3. c", 2),
        ("2. a\n1. b", 2),
        ("1. a\n2.", 2),
        ("", 1),
        ("nothing numbered", 2),
    ] {
        assert!(
            matches!(parse_batch(answer, n), Err(SpeechError::BadBatch(_))),
            "{answer:?}"
        );
    }
}

#[test]
fn prose_after_an_empty_entry_does_not_fill_it() {
    for (answer, n) in [
        ("1. a\n2.\nsome prose\n3. c", 3),
        ("1.\nprose", 1),
        ("1. a\n2.\n", 2),
    ] {
        assert!(
            matches!(parse_batch(answer, n), Err(SpeechError::BadBatch(_))),
            "{answer:?}"
        );
    }
    // A wrapped line after a filled entry still joins it.
    assert_eq!(parse_batch("1. a\nb", 1).unwrap(), ["a\nb"]);
}

#[test]
fn a_truncated_answer_is_a_bad_batch_even_with_the_right_count() {
    struct Fixed(Vec<u8>);
    impl HttpTransport for Fixed {
        fn post_json(
            &self,
            _: &str,
            _: &[(String, String)],
            _: &[u8],
            _: Duration,
        ) -> Result<HttpResponse, SpeechError> {
            Ok(HttpResponse {
                status: 200,
                headers: vec![],
                body: self.0.clone(),
            })
        }
    }
    let full = (1..=10)
        .map(|i| format!("{i}. riga {i}"))
        .collect::<Vec<_>>()
        .join("\n");
    let lines: Vec<String> = (1..=10).map(|i| format!("line {i}")).collect();
    let reply = |finish: &str| {
        json!({"choices": [{"message": {"content": full}, "finish_reason": finish}]})
            .to_string()
            .into_bytes()
    };
    assert!(parse_chat_reply(&reply("length")).unwrap().truncated);
    assert!(!parse_chat_reply(&reply("stop")).unwrap().truncated);
    assert!(
        !parse_chat_reply(br#"{"choices":[{"message":{"content":"x"}}]}"#)
            .unwrap()
            .truncated
    );
    for (finish, ok) in [("length", false), ("stop", true)] {
        let client = ChatClient::new(
            Arc::new(Fixed(reply(finish))),
            "http://x",
            "m",
            "subtitle lines",
        );
        let got = client.translate_batch(&[], &lines, "Italian");
        assert_eq!(got.is_ok(), ok, "{finish}: {got:?}");
        if !ok {
            assert!(matches!(got, Err(SpeechError::BadBatch(_))));
        }
    }
}

#[test]
fn body_and_content() {
    let body: Value = serde_json::from_slice(&chat_body("gemma", "hi", 300)).unwrap();
    assert_eq!(body["model"], "gemma");
    assert_eq!(
        body["messages"][0],
        json!({"role": "user", "content": "hi"})
    );
    assert_eq!(
        (body["temperature"].as_f64(), body["max_tokens"].as_u64()),
        (Some(0.1), Some(300))
    );
    assert_eq!(
        parse_chat_content(br#"{"choices":[{"message":{"role":"assistant","content":"1. x"}}]}"#)
            .unwrap(),
        "1. x"
    );
    assert!(parse_chat_content(br#"{"choices":[]}"#).is_err());
}

#[test]
fn local_transport_refuses_remote_and_https() {
    let err = |url: &str| {
        LocalHttp
            .post_json(url, &[], b"{}", Duration::from_secs(1))
            .unwrap_err()
    };
    assert!(matches!(
        err("https://127.0.0.1/v1"),
        SpeechError::Unsupported(_)
    ));
    assert!(matches!(
        err("http://example.com/v1"),
        SpeechError::Unsupported(_)
    ));
    assert!(matches!(err("nonsense"), SpeechError::Unsupported(_)));
}

#[test]
fn local_transport_does_not_follow_redirects() {
    let raw = b"HTTP/1.1 307 Temporary Redirect\r\nLocation: http://127.0.0.1:9/other\r\nContent-Length: 0\r\n\r\n".to_vec();
    let (port, server) = serve_once(raw);
    let resp = LocalHttp
        .post_json(
            &format!("http://127.0.0.1:{port}/v1/chat/completions"),
            &[],
            b"{}",
            Duration::from_secs(5),
        )
        .unwrap();
    assert_eq!(resp.status, 307);
    assert_eq!(resp.header("location"), Some("http://127.0.0.1:9/other"));
    assert!(matches!(
        resp.error_for_status(),
        Err(SpeechError::Status { code: 307, .. })
    ));
    let req = String::from_utf8_lossy(&server.join().unwrap()).into_owned();
    assert!(req.starts_with("POST /v1/chat/completions HTTP/1.1"));
}

#[test]
fn chat_client_over_a_real_local_socket() {
    let reply = json!({"choices": [{"message": {"content": "1. Ciao\n2. Addio"}}]}).to_string();
    let (port, server) = serve_once(ok_json(&reply));
    let client = ChatClient::new(
        Arc::new(LocalHttp),
        &format!("http://127.0.0.1:{port}"),
        "gemma",
        "subtitle lines",
    );
    let got = client
        .translate_batch(&s(&["ctx"]), &s(&["Hello", "Bye"]), "Italian")
        .unwrap();
    assert_eq!(got, ["Ciao", "Addio"]);
    let req = String::from_utf8_lossy(&server.join().unwrap()).into_owned();
    assert!(req.starts_with("POST /v1/chat/completions HTTP/1.1"));
    assert!(!req.to_lowercase().contains("authorization:") && req.contains("> ctx"));
}

#[test]
fn a_chat_client_with_a_key_sends_it_as_a_bearer_token() {
    let reply = json!({"choices": [{"message": {"content": "1. Ciao"}}]}).to_string();
    let (port, server) = serve_once(ok_json(&reply));
    let client = ChatClient::new(
        Arc::new(LocalHttp),
        &format!("http://127.0.0.1:{port}"),
        "gemma",
        "subtitle lines",
    )
    .with_api_key("k3y");
    client
        .translate_batch(&[], &s(&["Hello"]), "Italian")
        .unwrap();
    let req = String::from_utf8_lossy(&server.join().unwrap()).into_owned();
    assert!(req.contains("Authorization: Bearer k3y\r\n"), "{req}");
}

struct Scripted(Mutex<Vec<Result<String, SpeechError>>>, Mutex<Vec<String>>);

impl HttpTransport for Scripted {
    fn post_json(
        &self,
        _url: &str,
        _headers: &[(String, String)],
        body: &[u8],
        _timeout: Duration,
    ) -> Result<HttpResponse, SpeechError> {
        let v: Value = serde_json::from_slice(body).unwrap();
        self.1
            .lock()
            .unwrap()
            .push(v["messages"][0]["content"].as_str().unwrap().to_string());
        self.0
            .lock()
            .unwrap()
            .remove(0)
            .map(|content| HttpResponse {
                status: 200,
                headers: vec![],
                body: json!({"choices": [{"message": {"content": content}}]})
                    .to_string()
                    .into_bytes(),
            })
    }
}

fn scripted(answers: Vec<Result<String, SpeechError>>) -> (ChatClient, Arc<Scripted>) {
    let t = Arc::new(Scripted(Mutex::new(answers), Mutex::new(Vec::new())));
    (
        ChatClient::new(t.clone(), "http://x", "m", "subtitle lines"),
        t,
    )
}

fn cues(n: usize) -> Vec<Cue> {
    (0..n)
        .map(|i| Cue::new(i as f64, i as f64 + 0.5, format!("line {i}")))
        .collect()
}

#[test]
fn translate_cues_batches_ten_with_two_lines_of_context_and_keeps_timings() {
    let answer = |n: usize, from: usize| {
        Ok((1..=n)
            .map(|i| format!("{i}. riga {}", from + i - 1))
            .collect::<Vec<_>>()
            .join("\n"))
    };
    let (client, t) = scripted(vec![answer(10, 0), answer(3, 10)]);
    let mut done = Vec::new();
    let out = client
        .translate_cues(&cues(13), "Italian", |n| done.push(n))
        .unwrap();
    assert_eq!(done, [10, 13]);
    assert_eq!(
        (out[12].start, out[12].end, out[12].text.as_str()),
        (12.0, 12.5, "riga 12")
    );
    let prompts = t.1.lock().unwrap();
    assert!(!prompts[0].contains("Context (do not translate)"));
    assert!(prompts[1].contains(
        "Context (do not translate):\n> line 8\n> line 9\n\nLines to translate:\n1. line 10\n"
    ));
}

#[test]
fn earlier_lines_are_sent_as_context() {
    let (client, t) = scripted(vec![Ok("1. uno".into())]);
    let before = cues(2);
    let out = client
        .translate_cues_after(&before, &[Cue::new(9.0, 9.5, "next")], "Italian", |_| {})
        .unwrap();
    assert_eq!(out[0].text, "uno");
    assert!(t.1.lock().unwrap()[0].contains("> line 0\n> line 1\n"));
}

#[test]
fn a_broken_batch_is_redone_line_by_line() {
    let (client, t) = scripted(vec![
        Ok("1. only one".into()),
        Ok("1. uno".into()),
        Ok("garbage\n7. x".into()),
    ]);
    let out = client.translate_cues(&cues(2), "Italian", |_| {}).unwrap();
    // The second single line also fails to map: it is kept untranslated.
    assert_eq!(
        out.iter().map(|c| c.text.as_str()).collect::<Vec<_>>(),
        ["uno", "line 1"]
    );
    assert_eq!(t.1.lock().unwrap().len(), 3);
}

#[test]
fn a_line_that_stays_untranslated_is_flagged_so_that_it_can_be_retried() {
    let (client, _t) = scripted(vec![
        Ok("1. only one".into()),
        Ok("1. uno".into()),
        Ok("garbage\n7. x".into()),
    ]);
    let out = client
        .translate_cues_detailed(&Sentences::read(&[]), &[], &cues(2), &[], "Italian", |_| {})
        .unwrap();
    assert_eq!(
        out.iter()
            .map(|t| (t.cue.text.as_str(), t.done))
            .collect::<Vec<_>>(),
        [("uno", true), ("line 1", false)]
    );
    let (client, _t) = scripted(vec![Ok("1. uno\n2. due".into())]);
    assert!(
        client
            .translate_cues_detailed(&Sentences::read(&[]), &[], &cues(2), &[], "Italian", |_| {})
            .unwrap()
            .iter()
            .all(|t| t.done)
    );
}

#[test]
fn transport_errors_stop_the_translation() {
    let (client, _t) = scripted(vec![Err(SpeechError::Timeout)]);
    assert_eq!(
        client
            .translate_cues(&cues(3), "Italian", |_| {})
            .unwrap_err(),
        SpeechError::Timeout
    );
}

#[test]
fn the_log_gets_the_status_and_a_fixed_reason_never_the_answer() {
    use super::SpeechError as E;
    let status = |code| {
        describe_failure(&E::Status {
            code,
            body: "invalid key sk-secret-123, the prompt was: hello".into(),
        })
    };
    assert_eq!(status(401), "status 401 (key refused)");
    assert_eq!(status(403), "status 403 (forbidden)");
    assert_eq!(status(404), "status 404 (model or address not found)");
    assert_eq!(status(429), "status 429 (too many requests)");
    assert_eq!(status(400), "status 400 (request refused)");
    assert_eq!(status(307), "status 307 (redirect not followed)");
    assert_eq!(status(500), "status 500 (server error)");
    assert_eq!(describe_failure(&E::Timeout), "timed out");
    // The error itself no longer carries the body either.
    assert!(
        !E::Status {
            code: 500,
            body: "secret".into()
        }
        .to_string()
        .contains("secret")
    );
}

#[test]
fn failures_are_named_by_what_the_user_can_do() {
    use super::SpeechError as E;
    let status = |code| E::Status {
        code,
        body: String::new(),
    };
    assert_eq!(translate_failure(&status(400)), TranslateFail::Server(400));
    assert_eq!(translate_failure(&status(502)), TranslateFail::Server(502));
    assert_eq!(translate_failure(&E::Timeout), TranslateFail::Timeout);
    assert_eq!(
        translate_failure(&E::Http("x".into())),
        TranslateFail::Network
    );
    assert_eq!(
        translate_failure(&E::Io("x".into())),
        TranslateFail::Network
    );
    assert_eq!(
        translate_failure(&E::Parse("x".into())),
        TranslateFail::Other
    );
    assert_eq!(
        translate_failure(&E::BadBatch("x".into())),
        TranslateFail::Other
    );
    assert_eq!(
        translate_failure(&E::Unsupported("x".into())),
        TranslateFail::Other
    );
    // An answer that cannot be understood and a refusal end the translation; the rest is tried again.
    for fail in [
        TranslateFail::Other,
        TranslateFail::Server(401),
        TranslateFail::Server(403),
        TranslateFail::Server(404),
    ] {
        assert!(is_final(fail), "{fail:?}");
    }
    for fail in [
        TranslateFail::Network,
        TranslateFail::Timeout,
        TranslateFail::Server(429),
        TranslateFail::Server(500),
        TranslateFail::Server(503),
    ] {
        assert!(!is_final(fail), "{fail:?}");
    }
}

#[test]
fn a_chatty_answer_for_a_single_line_is_not_taken_as_its_translation() {
    let line = s(&["Hello"]);
    let chatty = s(&["Sure! Here is the translation you asked for, with some notes about it"]);
    assert!(matches!(
        check_single_answer(&line, &chatty),
        Err(SpeechError::BadBatch(_))
    ));
    assert!(check_single_answer(&line, &s(&["Ciao a tutti"])).is_ok());
    // A batch of several lines is checked by its numbering, not by length.
    assert!(check_single_answer(&s(&["a", "b"]), &chatty).is_ok());
}

fn timed(texts: &[&str]) -> Vec<Cue> {
    texts
        .iter()
        .enumerate()
        .map(|(i, t)| Cue::new(i as f64 * 3.0, i as f64 * 3.0 + 3.0, *t))
        .collect()
}

fn texts(cues: &[Cue]) -> Vec<&str> {
    cues.iter().map(|c| c.text.as_str()).collect()
}

const SEA: &str =
    "Aveva il mare, gli uccelli e una piccola radio che funzionava solo quando pioveva.";

#[test]
fn a_sentence_cut_over_lines_is_sent_whole_and_comes_back_on_the_same_lines() {
    let (client, t) = scripted(vec![Ok(format!("1. Era solo?\n2. {SEA}"))]);
    let source = timed(&[
        "Was he lonely?",
        "He had the sea,",
        "the birds, and a small radio that worked only when it",
        "rained.",
    ]);
    let mut done = Vec::new();
    let out = client
        .translate_cues(&source, "Italian", |n| done.push(n))
        .unwrap();
    assert_eq!(
        texts(&out),
        [
            "Era solo?",
            "Aveva il mare,",
            "gli uccelli e una piccola radio che funzionava solo quando",
            "pioveva.",
        ]
    );
    assert!(
        out.iter()
            .zip(&source)
            .all(|(a, b)| (a.start, a.end) == (b.start, b.end))
    );
    assert_eq!(done, [4]);
    assert!(t.1.lock().unwrap()[0].ends_with(
        "Lines to translate:\n1. Was he lonely?\n\
         2. He had the sea, the birds, and a small radio that worked only when it rained.\n"
    ));
}

#[test]
fn a_sentence_that_crosses_the_border_is_translated_whole_and_only_the_asked_lines_come_back() {
    let (client, t) = scripted(vec![Ok(format!("1. {SEA}"))]);
    let all = timed(&[
        "He had the sea,",
        "the birds, and a small radio that worked only when it",
        "rained.",
    ]);
    let out = client
        .translate_cues_detailed(
            &Sentences::read(&all),
            &all[..1],
            &all[1..2],
            &all[2..],
            "Italian",
            |_| {},
        )
        .unwrap();
    assert_eq!(out.len(), 1);
    assert_eq!(
        out[0].cue,
        Cue::new(
            3.0,
            6.0,
            "gli uccelli e una piccola radio che funzionava solo quando"
        )
    );
    assert!(t.1.lock().unwrap()[0].contains("1. He had the sea, the birds, and a small radio"));
}

#[test]
fn an_answer_with_a_long_line_given_twice_is_a_bad_batch() {
    let lines = s(&["He kept the lamp for 32 years.", "He climbed 180 steps."]);
    let twice = s(&[
        "Saliva 180 gradini ogni sera.",
        "Saliva 180 gradini ogni sera.",
    ]);
    assert!(matches!(
        check_repeats(&lines, &twice),
        Err(SpeechError::BadBatch(_))
    ));
    // Short answers may be the same, and so may the answers to the same line.
    assert!(check_repeats(&s(&["Thanks.", "Thank you."]), &s(&["Grazie.", "Grazie."])).is_ok());
    assert!(check_repeats(&s(&["Go up there.", "go up there."]), &twice).is_ok());
}

#[test]
fn a_padded_batch_is_redone_one_by_one_and_a_copied_answer_is_asked_again_without_context() {
    let copied = "Non conosceva il suo nome.";
    let (client, t) = scripted(vec![
        Ok(format!("1. {copied}\n2. {copied}")),
        Ok(format!("1. {copied}")),
        Ok(format!("1. {copied}")),
        Ok("1. Vengo ancora qui la domenica.".into()),
    ]);
    let source = timed(&["He never knew his name.", "I still come here on Sundays."]);
    let out = client.translate_cues(&source, "Italian", |_| {}).unwrap();
    assert_eq!(texts(&out), [copied, "Vengo ancora qui la domenica."]);
    let prompts = t.1.lock().unwrap();
    assert!(prompts[2].contains("Context (do not translate):\n> He never knew his name.\n"));
    assert!(!prompts[3].contains("Context (do not translate)"));
}

#[test]
fn a_sentence_that_cannot_be_shared_out_is_translated_line_by_line() {
    let (client, _) = scripted(vec![
        Ok("1. Vattene.".into()),
        Ok("1. Vai".into()),
        Ok("1. via.".into()),
    ]);
    let out = client
        .translate_cues(&timed(&["Go", "away."]), "Italian", |_| {})
        .unwrap();
    assert_eq!(texts(&out), ["Vai", "via."]);
}
