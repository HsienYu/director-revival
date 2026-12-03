//! Debug aid: write a viewer whose data is hostile, to check in a browser
//! that nothing from the data becomes markup or script.
//! Usage: cargo run -p revival-core --example hostile_viewer -- <empty dir>
use revival_core::export::{Report, Row};
use revival_core::viewer::{self, MovieExport};
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let out = std::path::PathBuf::from(
        std::env::args()
            .nth(1)
            .ok_or("usage: hostile_viewer <dir>")?,
    );
    std::fs::create_dir_all(out.join("lingo"))?;
    std::fs::write(
        out.join("lingo/evil.ls"),
        "put \"</script><img src=x onerror=document.title='PWNED-LINGO'>\"\n",
    )?;
    let row = |member, name: &str| Row {
        library: "lib</script><b>".into(),
        member,
        kind: "field".into(),
        name: name.into(),
        status: "exported",
        note: "<img src=x onerror=document.title='PWNED-NOTE'>".into(),
        ..Row::default()
    };
    let report = Report {
        rows: vec![
            row(1, "\"><img src=x onerror=document.title='PWNED-NAME'>"),
            row(2, "a#b?c%2e%2e"),
        ],
        ..Report::default()
    };
    viewer::build(
        &out,
        "<script>document.title='PWNED-TITLE'</script>",
        &[MovieExport {
            label: "m".into(),
            dir: String::new(),
            report,
        }],
    )?;
    Ok(())
}
