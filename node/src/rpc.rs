use crate::{
    pow::{self, VanityPow},
    service::{Client, Importer, Pool},
};
use codec::{DecodeAll, Encode};
use jsonrpsee::{types::ErrorObjectOwned, RpcModule};
use sc_consensus::{BlockImportParams, ImportResult, Verifier};
use sc_transaction_pool_api::{InPoolTransaction, TransactionPool};
use serde::Deserialize;
use serde_json::{json, Value};
use sp_api::ProvideRuntimeApi;
use sp_blockchain::HeaderBackend;
use sp_core::{H160, H256, U256};
use sp_runtime::{traits::Header as _, Digest, DigestItem, OpaqueExtrinsic};
use std::sync::Arc;
use vanite_runtime::{
    ledger::{VanityIssuance, VanityLedger},
    OpaqueBlock as Block,
};
use vanity_bounties::{Job, Status, ENGINE};

fn err(e: impl std::fmt::Display) -> ErrorObjectOwned {
    ErrorObjectOwned::owned(-32001, e.to_string(), None::<()>)
}
fn bytes(s: &str, max: usize) -> Result<Vec<u8>, ErrorObjectOwned> {
    let s = s.strip_prefix("0x").unwrap_or(s);
    if s.len() > max * 2 {
        return Err(err("input too long"));
    }
    hex::decode(s).map_err(err)
}
fn fixed<const N: usize>(s: &str) -> Result<[u8; N], ErrorObjectOwned> {
    bytes(s, N)?
        .try_into()
        .map_err(|_| err("incorrect byte length"))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WorkRequest {
    recipient: H160,
    base: String,
    extra: String,
    timestamp: Option<u64>,
    parent: Option<H256>,
    /// Missing selects the local transaction pool. An explicit empty list builds an empty block.
    transactions: Option<Vec<String>>,
}

fn template(
    client: &Client,
    pool: &Pool,
    schedule: pow::Schedule,
    req: WorkRequest,
) -> Result<Value, ErrorObjectOwned> {
    let info = client.info();
    let parent_hash = req.parent.unwrap_or(info.best_hash);
    let parent = client.expect_header(parent_hash).map_err(err)?;
    let parent_time = pow::parent_time(&parent, schedule).map_err(err)?;
    let now = std::time::UNIX_EPOCH.elapsed().map_err(err)?.as_secs();
    let job = Job {
        timestamp: req
            .timestamp
            .unwrap_or(now.max(parent_time.saturating_add(1))),
        recipient: req.recipient,
        base: fixed(&req.base)?,
        extra: fixed(&req.extra)?,
    };
    if job.timestamp <= parent_time
        || job.timestamp > now.saturating_add(120)
        || vanity_bounties::wire::point(&job.base).is_none()
    {
        return Err(err("invalid mining timestamp or base"));
    }
    let digest = Digest {
        logs: vec![DigestItem::PreRuntime(ENGINE, job.encode())],
    };
    let mut builder = sc_block_builder::BlockBuilderBuilder::new(client)
        .on_parent_block(parent_hash)
        .with_parent_block_number(*parent.number())
        .with_inherent_digests(digest)
        .build()
        .map_err(err)?;
    if let Some(transactions) = req.transactions {
        if transactions.len() > 1000 {
            return Err(err("too many transactions"));
        }
        for payload in transactions {
            let xt = extrinsic(&payload)?;
            builder.push(xt).map_err(err)?;
        }
    } else {
        let claim_prefix = "VaniteClaim".encode();
        let mut ordinary = 0;
        let mut claims = 0;
        for pending in pool.ready() {
            let is_claim = pending
                .provides()
                .iter()
                .any(|tag| tag.starts_with(&claim_prefix));
            let (attempts, limit) = if is_claim {
                (&mut claims, 32)
            } else {
                (&mut ordinary, 1000)
            };
            if *attempts >= limit {
                continue;
            }
            *attempts += 1;
            // Invalid or stale pool entries must not keep other valid transactions out of a proposal.
            let _ = builder.push(pending.data().as_ref().clone());
        }
    }
    let proposal = builder.build().map_err(err)?.block;
    let t = pow::target(schedule, *parent.number(), parent_time);
    let pre = pow::preheader(info.genesis_hash, &parent, proposal.header.hash(), &job, t);
    Ok(
        json!({"block":hex::encode(proposal.encode()), "preheader":hex::encode(pre), "target":t.to_string()}),
    )
}

fn extrinsic(payload: &str) -> Result<OpaqueExtrinsic, ErrorObjectOwned> {
    let raw = bytes(payload, 1024)?;
    OpaqueExtrinsic::try_from_encoded_extrinsic(&raw).map_err(err)
}

pub fn methods(
    client: Arc<Client>,
    pool: Arc<Pool>,
    importer: Importer,
    schedule: pow::Schedule,
) -> Result<RpcModule<()>, jsonrpsee::core::RegisterMethodError> {
    let mut module = RpcModule::new(());
    let c = client.clone();
    let work_slots = Arc::new(tokio::sync::Semaphore::new(2));
    module.register_blocking_method("vanity_getWork", move |params, _, _| {
        let _slot = work_slots
            .try_acquire()
            .map_err(|_| err("mining template capacity reached"))?;
        let (req,): (WorkRequest,) = params.parse()?;
        template(&c, &pool, schedule, req)
    })?;
    let c = client.clone();
    let import_slots = Arc::new(tokio::sync::Semaphore::new(2));
    module.register_async_method("vanity_submitWork", move |params, _, _| {
        let c = c.clone();
        let importer = importer.clone();
        let slots = import_slots.clone();
        async move {
            let _slot = slots
                .try_acquire()
                .map_err(|_| err("mining submission capacity reached"))?;
            let (block, counter): (String, u64) = params.parse()?;
            let data = bytes(&block, 1024 * 1024)?;
            let mut block = Block::decode_all(&mut &data[..]).map_err(err)?;
            block.header.digest_mut().push(pow::seal(counter));
            let id = block.header.hash();
            let mut params = BlockImportParams::new(sp_consensus::BlockOrigin::Own, block.header);
            params.body = Some(block.extrinsics);
            let checked = sc_consensus_pow::PowVerifier::new(VanityPow(c, schedule))
                .verify(params)
                .await
                .map_err(err)?;
            match importer.import_block(checked).await.map_err(err)? {
                ImportResult::Imported(_) | ImportResult::AlreadyInChain => Ok(id),
                other => Err(err(format!("block import: {other:?}"))),
            }
        }
    })?;
    let c = client.clone();
    module.register_method("vanity_fee", move |params, _, _| {
        let (data, at): (String, Option<H256>) = params.parse()?;
        let raw = bytes(&data, 1024)?;
        let xt = vanite_runtime::UncheckedExtrinsic::decode_all(&mut &raw[..]).map_err(err)?;
        c.runtime_api()
            .fee(at.unwrap_or(c.info().best_hash), xt, raw.len() as u32)
            .map_err(err)
    })?;
    let c = client.clone();
    module.register_method("vanity_outcomes", move |params, _, _| {
        let (at,): (H256,) = params.parse()?;
        c.runtime_api().outcomes(at).map_err(err)
    })?;
    let c = client.clone();
    module.register_method("vanity_account", move |params, _, _| {
        let (who, at): (H160, Option<H256>) = params.parse()?;
        let (free, held, nonce) = c
            .runtime_api()
            .account(at.unwrap_or(c.info().best_hash), who)
            .map_err(err)?;
        Ok::<_, ErrorObjectOwned>(json!({"free":free,"held":held,"nonce":nonce}))
    })?;
    let c = client.clone();
    module.register_method("vanity_bounty", move |params, _, _| {
        let (id, at): (H256,Option<H256>) = params.parse()?;
        let value = c.runtime_api().bounty(at.unwrap_or(c.info().best_hash), id).map_err(err)?;
        Ok::<_,ErrorObjectOwned>(value.map(|r| {
            let state = match r.status {
                Status::Open => json!({"status":"open"}),
                Status::Paid { finder, scalar, height } => json!({"status":"paid","finder":finder,"scalar":hex::encode(scalar),"height":height}),
            };
            json!({"amount":r.amount,"funder":r.funder,"refund":r.refund,"opening":r.opening,"state":state,
                "buyer":hex::encode(r.buyer), "kind":if r.kind == 1 {"prefix"} else {"suffix"},
                "pattern":String::from_utf8_lossy(&r.pattern)})
        }))
    })?;
    let c = client.clone();
    module.register_method("vanity_issuance", move |params, _, _| {
        let (height, at): (u64, Option<H256>) = params.parse()?;
        let at = at.unwrap_or(c.info().best_hash);
        let policy = c.runtime_api().issuance(at, height).map_err(err)?;
        Ok::<_, ErrorObjectOwned>(json!({
            "at": at, "subsidy_height": height, "decimals": policy.decimals,
            "halving_interval": policy.halving_interval, "supply_ceiling": policy.supply_ceiling.to_string(),
            "initial_subsidy": policy.initial_subsidy.to_string(), "subsidy": policy.subsidy.to_string(),
            "total_issuance": policy.total_issuance.to_string(),
        }))
    })?;
    module.register_method("vanity_tip", move |_, _, _| {
        let info = client.info();
        let work = sc_consensus_pow::PowAux::<U256>::read::<_, Block>(&*client, &info.best_hash)
            .map_err(err)?;
        Ok::<_, ErrorObjectOwned>(json!({"height":info.best_number,"hash":info.best_hash,
            "genesis":info.genesis_hash,"work":work.total_difficulty.to_string()}))
    })?;
    Ok(module)
}
