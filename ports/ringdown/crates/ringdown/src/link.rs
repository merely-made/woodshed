use alloc::vec::Vec;
use core::time::Duration;

#[allow(
    async_fn_in_trait,
    reason = "Send is deliberately not required; see the module docs"
)]
pub trait Link {
    type Error;

    async fn write(&self, bytes: &[u8], with_response: bool) -> Result<(), Self::Error>;

    async fn read_response(&self) -> Result<Vec<u8>, Self::Error>;

    async fn next_notification(&mut self, within: Duration) -> Option<Vec<u8>>;

    async fn disconnect(self) -> Result<(), Self::Error>
    where
        Self: Sized;

    fn write_len_hint(&self) -> Option<usize> {
        None
    }
}
