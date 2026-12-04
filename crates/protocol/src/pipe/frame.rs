use crate::{MAX_FRAME, VERSION};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

#[derive(Serialize, Deserialize)]
struct Packet<T> {
    version: u16,
    body: T,
}

pub(super) async fn read<T: DeserializeOwned>(p: &mut (impl AsyncRead + Unpin)) -> Result<T> {
    let len = p.read_u32_le().await? as usize;
    ensure!(len > 0 && len <= MAX_FRAME, "Invalid control frame size");
    let mut data = vec![0; len];
    p.read_exact(&mut data).await?;
    let packet: Packet<T> = serde_json::from_slice(&data)?;
    ensure!(packet.version == VERSION, "Unsupported protocol version");
    Ok(packet.body)
}
pub(super) async fn write<T: Serialize>(p: &mut (impl AsyncWrite + Unpin), body: T) -> Result<()> {
    let data = serde_json::to_vec(&Packet {
        version: VERSION,
        body,
    })?;
    ensure!(
        data.len() <= MAX_FRAME,
        "Response too large; request a smaller page"
    );
    p.write_u32_le(data.len() as u32).await?;
    p.write_all(&data).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;
    use tokio::runtime::Builder;

    #[test]
    fn rejects_invalid_frame_without_waiting_for_payload() {
        let rt = Builder::new_current_thread().build().unwrap();
        for n in [0u32, MAX_FRAME as u32 + 1] {
            let bytes = n.to_le_bytes();
            assert!(rt.block_on(read::<Value>(&mut bytes.as_slice())).is_err());
        }
        let mut bytes = Vec::new();
        rt.block_on(write(&mut bytes, true)).unwrap();
        assert!(
            rt.block_on(read::<bool>(&mut &bytes[..bytes.len() - 1]))
                .is_err()
        );
        assert!(rt.block_on(read::<bool>(&mut bytes.as_slice())).unwrap());
    }
}
