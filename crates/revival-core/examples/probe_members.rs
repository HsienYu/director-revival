//! Debug aid: list members of a movie with kind, children and info items.
//! Usage: cargo run -p revival-core --example probe_members -- <movie> [kind filter]
use revival_core::{cast, riff::Movie};
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let path = args.next().ok_or("usage: probe_members <movie> [kind]")?;
    let filter = args.next();
    let data = std::fs::read(path)?;
    let movie = Movie::parse(&data)?;
    for m in cast::members(&movie)? {
        let kind = format!("{:?}", m.kind);
        if filter
            .as_deref()
            .is_some_and(|f| !kind.eq_ignore_ascii_case(f))
        {
            continue;
        }
        let mut kids: Vec<String> = m.children.keys().map(|k| k.to_string()).collect();
        kids.sort();
        println!(
            "lib {} #{} {kind} {:?} children={kids:?} info={}B spec={}B",
            m.library,
            m.number,
            m.name,
            m.info.len(),
            m.specific.len()
        );
    }
    Ok(())
}
