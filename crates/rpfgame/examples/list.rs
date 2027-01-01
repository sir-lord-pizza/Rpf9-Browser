//! Lists what is at a path: cargo run --profile desktop -p rpfgame --example list -- <game folder> <path> [all]
use rpfgame::{Again, Game, NameChoice, Names, Walk};

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let game = Game::new();
    game.open(args.first().map(String::as_ref).unwrap_or(".".as_ref()), Again::Skip)?;
    game.take_names(Names::load(&NameChoice::default()).engine);
    let (place, _) = game.find(args.get(1).map_or("", String::as_str))?;
    if args.get(2).is_some_and(|a| a == "all") {
        game.walk(&place, Walk::default()).iter().for_each(|(path, x)| println!("{}\t{path}", x.size));
    } else {
        game.list(&place)?.iter().for_each(|x| println!("{}\t{:?}\t{}", x.size, x.kind, x.name));
    }
    Ok(())
}
