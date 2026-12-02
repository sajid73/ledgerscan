//! Developer and support tool.
//!   regscan hash-password <password>   prints the Argon2id hash to build into the app
//!   regscan check-password <password>  tells whether this build accepts the password
//!   regscan scanners                   lists WIA scanners (Windows)
//!   regscan books <root>               lists register books under a root folder

use scan::Scanner;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let code = match args.first().map(String::as_str) {
        Some("hash-password") => match args.get(1) {
            Some(p) => {
                println!("{}", engine::hash_password(p));
                0
            }
            None => usage(),
        },
        Some("check-password") => match args.get(1) {
            Some(p) if engine::verify_password(p) => {
                println!("This build accepts that password.");
                0
            }
            Some(_) => {
                println!("This build does NOT accept that password.");
                1
            }
            None => usage(),
        },
        Some("scanners") => match scan::WiaScanner::new().devices() {
            Ok(d) if d.is_empty() => {
                println!("No scanner found.");
                0
            }
            Ok(d) => {
                for s in d {
                    println!("{}\t{}", s.name, s.id);
                }
                0
            }
            Err(e) => {
                eprintln!("{e}");
                1
            }
        },
        Some("books") => match args.get(1) {
            Some(root) => match store::Library::new(root).and_then(|l| l.list_books()) {
                Ok(list) => {
                    for b in list {
                        println!("{}", serde_json::to_string(&b).unwrap());
                    }
                    0
                }
                Err(e) => {
                    eprintln!("{e}");
                    1
                }
            },
            None => usage(),
        },
        _ => usage(),
    };
    std::process::exit(code);
}

fn usage() -> i32 {
    eprintln!("usage: regscan hash-password <password> | check-password <password> | scanners | books <root>");
    2
}
