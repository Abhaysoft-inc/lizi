//! Preview the UI without OCR or a model:
//!   $env:LIZI_DEMO="command"   (also: table, reply, ask, summary, working, banner, error)
//! Handy for rehearsing the demo and for styling work.

use crate::types::{Action, Phase, Proposal, Task, Timings};
use std::time::{Duration, Instant};

fn timings(model_ms: f64, model: &str) -> Timings {
    Timings {
        stt_ms: 0.0,
        memory_ms: 18.0,
        capture_ms: 38.0,
        ocr_ms: 212.0,
        route_ms: 0.1,
        model_ms,
        total_ms: 38.0 + 212.0 + model_ms + 20.0,
        model: model.into(),
    }
}

pub fn phase(kind: &str) -> Option<Phase> {
    let p = |task, summary: &str, action, t| {
        Phase::Ready(Box::new(Proposal {
            task,
            summary: summary.into(),
            action,
            timings: t,
            target_hwnd: 0,
            process: "demo".into(),
            blocked: None,
            heard: None,
            memories_used: 2,
            title: "demo".into(),
            context: String::new(),
        }))
    };
    Some(match kind {
        "command" => p(
            Task::TerminalFix,
            "Python can't find the 'requests' package",
            Action::Command { cmd: "pip install requests".into(), shell: "powershell".into() },
            timings(640.0, "qwen3-vl:4b-instruct"),
        ),
        "table" => p(
            Task::Table,
            "Found a table: 5 rows × 4 columns",
            Action::Table {
                rows: vec![
                    vec!["Particulars".into(), "FY24".into(), "FY25".into(), "Change".into()],
                    vec!["Revenue".into(), "1,24,500".into(), "1,41,200".into(), "13.4%".into()],
                    vec!["EBITDA".into(), "31,200".into(), "36,900".into(), "18.3%".into()],
                    vec!["Net profit".into(), "18,450".into(), "21,030".into(), "14.0%".into()],
                    vec!["EPS (₹)".into(), "42.1".into(), "47.9".into(), "13.8%".into()],
                ],
            },
            Timings { model_ms: 0.0, total_ms: 268.0, ..timings(0.0, "none (OCR geometry)") },
        ),
        "reply" => p(
            Task::Reply,
            "Rahul asks if the demo is ready by 6",
            Action::Reply {
                text: "Haan bro, almost done! Final testing chal rahi hai, 6 baje tak pakka ready. Will ping you once it's up.".into(),
            },
            timings(820.0, "qwen3-vl:4b-instruct"),
        ),
        "task" => {
            use crate::agent::Step;
            let mut ph = phase("reply")?;
            if let Phase::Ready(p) = &mut ph {
                p.task = Task::Agent;
                p.heard = Some("hackathon naam ka folder bana do desktop pe aur lofi chala do".into());
                p.summary = "Create folder and play lofi".into();
                p.action = Action::Plan {
                    steps: vec![
                        Step::CreateFolder { path: "Desktop/hackathon".into() },
                        Step::OpenFolder { path: "Desktop/hackathon".into() },
                        Step::WebSearch { query: "lofi".into(), site: "youtube".into() },
                        Step::Volume { action: "set".into(), level: 30 },
                    ],
                };
            }
            ph
        }
        "notice" => Phase::Notice("Done: 4 steps".into(), Instant::now() + Duration::from_secs(3600)),
        "working" => Phase::Working { since: Instant::now(), label: "Reading your screen…" },
        "listening" => Phase::Listening(Instant::now()),
        "voice" => {
            let mut ph = phase("reply")?;
            if let Phase::Ready(p) = &mut ph {
                p.heard = Some("reply saying I'll be there by 7".into());
                p.summary = "Rahul asks when you're coming".into();
                p.action = Action::Reply { text: "Hey! I'll be there by 7, leaving in a bit. See you soon.".into() };
                p.timings.stt_ms = 310.0;
                p.timings.total_ms += 310.0;
            }
            ph
        }
        "ask" => p(
            Task::PdfSummary,
            "Summarize what's on this page?",
            Action::AskSummary { text: String::new() },
            timings(0.0, "none (asks first)"),
        ),
        "summary" => p(
            Task::PdfSummary,
            "Hebb learning and Rosenblatt's perceptron",
            Action::Summary {
                text: "• Hebb rule: start with zero weights; for each training pair set the inputs and output, then add x·y to each weight and y to the bias.\n\
                       • One pass over the data, with no error-based stopping condition.\n\
                       • Example: an OR gate with bipolar inputs ends with w1 = 2, w2 = 2, b = 2.\n\
                       • Rosenblatt's perceptron (1958): a single neuron that weights its inputs, adds a bias and applies a step function to output 0 or 1.\n\
                       • It is a supervised algorithm for binary classification."
                    .into(),
            },
            timings(940.0, "qwen3:1.7b"),
        ),
        "banner" => Phase::Banner(Instant::now() + Duration::from_secs(3600)),
        "error" => Phase::Error("Ollama not reachable on 127.0.0.1:11434. Is it running?".into()),
        _ => return None,
    })
}
