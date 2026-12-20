```no_run
async fn run() -> Result<(), ringdown_ble::TransportError> {
let found = ringdown_ble::discover(std::time::Duration::from_secs(10)).await?;
let mut guitar = ringdown_ble::connect(&found[0]).await?;
println!("{:?}", guitar.status().await?);
Ok(())
}
```
