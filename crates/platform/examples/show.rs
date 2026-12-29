//! Prints what the platform code reads, to compare with `ipconfig /all`.

fn main() -> std::io::Result<()> {
    use dns_derby_platform::*;
    for adapter in adapters()? {
        println!("{adapter:?}");
    }
    let active = active_adapter()?;
    println!("\nactive: {}", active.name);
    println!("set by hand: {:?}", configured_dns(&active.id)?);
    println!("in use: {:?}", effective_dns(&active.id)?);
    println!("traffic goes through a tunnel: {:?}", route_uses_tunnel());
    println!("ping 1.1.1.1: {:?}", ping([1, 1, 1, 1].into(), std::time::Duration::from_secs(1)));
    Ok(())
}
