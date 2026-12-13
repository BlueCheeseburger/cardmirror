//! Check flows against the Electron app's code: `flow_interop read <in.xlsx>
//! <out.json>` opens a flow it wrote, `flow_interop write <in.json>
//! <out.xlsx>` writes one for it to open, `flow_interop cites <in.json>`
//! prints the short cite of each string.
use cardmirror_core::flowdoc::{cite, xlsx, FlowDoc};

fn main() {
    let a: Vec<String> = std::env::args().collect();
    match a[1].as_str() {
        "read" => {
            let d = xlsx::xlsx_to_flow(&std::fs::read(&a[2]).unwrap()).unwrap();
            std::fs::write(&a[3], d.to_json().to_string()).unwrap();
        }
        "write" => {
            let d = FlowDoc::from_json(&serde_json::from_str(&std::fs::read_to_string(&a[2]).unwrap()).unwrap()).unwrap();
            std::fs::write(&a[3], xlsx::flow_to_xlsx(&d, "#1d4ed8", "#b91c1c")).unwrap();
        }
        _ => {
            let v: Vec<String> = serde_json::from_str(&std::fs::read_to_string(&a[2]).unwrap()).unwrap();
            println!("{}", serde_json::to_string(&v.iter().map(|c| cite::short_cite(c)).collect::<Vec<_>>()).unwrap());
        }
    }
}
