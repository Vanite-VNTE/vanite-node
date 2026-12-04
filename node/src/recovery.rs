//! Follow an unknown peer tip even when it is shorter than the selected chain.
use crate::{pow::VanityPow, service::Importer};
use sc_consensus::{BlockImportParams, ImportResult, Verifier};
use sc_network::PeerId;
use sc_network_common::sync::message::{
    BlockAttributes, BlockData, BlockRequest, Direction, FromBlock,
};
use sc_network_sync::{block_relay_protocol::BlockDownloader, SyncingService};
use sp_blockchain::HeaderBackend;
use sp_core::H256;
use sp_runtime::traits::Header as _;
use std::{
    collections::{HashMap, HashSet, VecDeque},
    sync::Arc,
    time::Duration,
};
use vanite_runtime::OpaqueBlock as Block;

const BATCH: u32 = 128;
const RECOVERY_SLOTS: usize = 8;

fn refresh_queue<K: Copy + Eq + std::hash::Hash, V>(
    queue: &mut VecDeque<K>,
    eligible: &HashMap<K, V>,
) {
    queue.retain(|peer| eligible.contains_key(peer));
    let queued: HashSet<_> = queue.iter().copied().collect();
    queue.extend(
        eligible
            .keys()
            .filter(|peer| !queued.contains(peer))
            .copied(),
    );
}

fn next_peers<K>(waiting: &mut VecDeque<K>, busy: usize) -> impl Iterator<Item = K> + '_ {
    let count = waiting.len().min(RECOVERY_SLOTS.saturating_sub(busy));
    waiting.drain(..count)
}

type Downloader = dyn BlockDownloader<Block>;

async fn fetch(
    downloader: &Downloader,
    peer: PeerId,
    height: u64,
    count: u32,
    bodies: bool,
) -> Result<Vec<BlockData<Block>>, String> {
    let mut fields = BlockAttributes::HEADER;
    if bodies {
        fields |= BlockAttributes::BODY;
    }
    let request = BlockRequest::<Block> {
        id: 0,
        fields,
        from: FromBlock::Number(height),
        direction: Direction::Ascending,
        max: Some(count),
    };
    let (wire, _) = tokio::time::timeout(
        Duration::from_secs(6),
        downloader.download_blocks(peer, request.clone()),
    )
    .await
    .map_err(|_| "block request timed out")?
    .map_err(|_| "request cancelled")?
    .map_err(|e| format!("{e:?}"))?;
    let blocks = downloader
        .block_response_into_blocks(&request, wire)
        .map_err(|e| format!("{e:?}"))?;
    if blocks.is_empty() || blocks.len() > count as usize {
        return Err("unexpected block count".into());
    }
    Ok(blocks)
}

async fn common(
    downloader: &Downloader,
    pow: &VanityPow,
    peer: PeerId,
    mut high: u64,
) -> Result<(u64, H256), String> {
    let mut low = 0;
    let mut hash = pow.0.info().genesis_hash;
    while high - low > 1 {
        let at = low + (high - low) / 2;
        let block = fetch(downloader, peer, at, 1, false).await?.pop().unwrap();
        let header = block.header.ok_or("missing locator header")?;
        if *header.number() != at || header.hash() != block.hash {
            return Err("invalid locator".into());
        }
        if pow
            .0
            .header(block.hash)
            .map_err(|e| e.to_string())?
            .is_some()
        {
            low = at;
            hash = block.hash;
        } else {
            high = at;
        }
    }
    Ok((low, hash))
}

async fn advance(
    downloader: &Downloader,
    pow: &VanityPow,
    importer: &Importer,
    peer: PeerId,
    tip: (u64, H256),
    cursor: Option<(u64, H256)>,
) -> Result<(u64, H256), String> {
    let (mut height, mut parent) = match cursor {
        Some(cursor) if cursor.0 < tip.0 => cursor,
        _ => tokio::time::timeout(
            Duration::from_secs(12),
            common(downloader, pow, peer, tip.0),
        )
        .await
        .map_err(|_| "locator timed out")??,
    };
    let count = (tip.0 - height).min(u64::from(BATCH)) as u32;
    let blocks = fetch(downloader, peer, height + 1, count, true).await?;
    for block in blocks {
        let header = block.header.ok_or("missing fork header")?;
        height += 1;
        if *header.number() != height
            || *header.parent_hash() != parent
            || header.hash() != block.hash
            || (height == tip.0 && block.hash != tip.1)
        {
            return Err("peer changed branch or supplied a discontinuous segment".into());
        }
        // Historical downloads still execute and verify every block. Announce the advertised
        // tip normally instead of treating every intermediate block as a new broadcast.
        let origin = if height == tip.0 {
            sp_consensus::BlockOrigin::NetworkBroadcast
        } else {
            sp_consensus::BlockOrigin::NetworkInitialSync
        };
        let mut params = BlockImportParams::new(origin, header);
        params.body = Some(block.body.ok_or("missing fork body")?);
        let verified = sc_consensus_pow::PowVerifier::new(pow.clone())
            .verify(params)
            .await
            .map_err(|e| e.to_string())?;
        match importer
            .import_block(verified)
            .await
            .map_err(|e| e.to_string())?
        {
            ImportResult::Imported(_) | ImportResult::AlreadyInChain => (),
            other => return Err(format!("fork import: {other:?}")),
        }
        parent = block.hash;
    }
    Ok((height, parent))
}

pub async fn run(
    sync: Arc<SyncingService<Block>>,
    downloader: Arc<Downloader>,
    pow: VanityPow,
    importer: Importer,
) {
    let mut cursors = HashMap::new();
    let mut retry_after = HashMap::new();
    let mut waiting = VecDeque::new();
    let mut active = HashMap::new();
    let mut tasks = tokio::task::JoinSet::new();
    loop {
        tokio::time::sleep(Duration::from_secs(1)).await;
        let Ok(peers) = sync.peers_info().await else {
            return;
        };
        cursors.retain(|id, _| peers.iter().any(|(peer, _)| peer == id));
        retry_after.retain(|id, until| {
            peers.iter().any(|(peer, _)| peer == id) && *until > std::time::Instant::now()
        });
        while let Some(joined) = tasks.try_join_next_with_id() {
            let (id, result) = match joined {
                Ok(value) => value,
                Err(error) => (error.id(), Err(error.to_string())),
            };
            let Some(peer) = active.remove(&id) else {
                continue;
            };

            match result {
                Ok(next) => {
                    cursors.insert(peer, next);
                }
                Err(error) => {
                    log::debug!(target: "vanity-fork", "peer {peer} recovery deferred: {error}");
                    cursors.remove(&peer);
                    retry_after.insert(peer, std::time::Instant::now() + Duration::from_secs(15));
                }
            }
        }
        let mut eligible = HashMap::new();
        for (peer, head) in peers {
            if head.best_number == 0 || pow.0.header(head.best_hash).ok().flatten().is_some() {
                cursors.remove(&peer);
            } else if !active.values().any(|p| *p == peer)
                && !retry_after.contains_key(&peer)
                && (cursors.contains_key(&peer) || head.best_number <= pow.0.info().best_number)
            {
                eligible.insert(peer, (head.best_number, head.best_hash));
            }
        }
        refresh_queue(&mut waiting, &eligible);
        for peer in next_peers(&mut waiting, active.len()) {
            let tip = eligible[&peer];
            let cursor = cursors.get(&peer).copied();
            let (downloader, pow, importer) = (downloader.clone(), pow.clone(), importer.clone());
            let task = tasks.spawn(async move {
                advance(&*downloader, &pow, &importer, peer, tip, cursor).await
            });
            active.insert(task.id(), peer);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn a_ready_peer_completes_while_another_download_is_pending() {
        let mut waiting = VecDeque::from([0, 1]);
        let mut tasks = tokio::task::JoinSet::new();
        for peer in next_peers(&mut waiting, 0) {
            tasks.spawn(async move {
                if peer == 0 {
                    std::future::pending::<()>().await
                }
                peer
            });
        }
        let completed = tokio::time::timeout(Duration::from_secs(1), tasks.join_next())
            .await
            .unwrap();
        assert_eq!(completed.unwrap().unwrap(), 1);
        assert_eq!(tasks.len(), 1);
    }

    #[test]
    fn waiting_peers_keep_their_turn_ahead_of_returning_and_new_peers() {
        let mut queue = VecDeque::from([3, 4, 5]);
        let eligible = HashMap::from([(1, ()), (4, ()), (5, ()), (6, ())]);
        refresh_queue(&mut queue, &eligible);
        assert_eq!(queue.pop_front(), Some(4));
        assert_eq!(queue.pop_front(), Some(5));
        assert_eq!(queue.len(), 2);
    }
}
