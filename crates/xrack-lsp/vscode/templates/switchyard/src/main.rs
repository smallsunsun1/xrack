xrack::include_modules!();

fn main() -> Result<(), String> {
    xrack::run(Switchyard::new())
}
