use crate::{
    pow::{Schedule, VanityPow, SCHEDULE_KEY},
    recovery, rpc,
};
use sc_consensus::{BlockCheckParams, BlockImport, BlockImportParams, ImportResult, LongestChain};
use sc_network_sync::{
    block_request_handler::BlockRequestHandler, service::network::NetworkServiceProvider,
};
use sc_service::config::{BlocksPruning, PruningMode};
use sc_service::{Configuration, TaskManager};
use sp_core::H256;
use std::sync::Arc;
use vanite_runtime::{OpaqueBlock as Block, RuntimeApi};

pub type Client = sc_service::TFullClient<
    Block,
    RuntimeApi,
    sc_executor::WasmExecutor<sp_io::SubstrateHostFunctions>,
>;
pub type Pool = sc_transaction_pool::TransactionPoolHandle<Block, Client>;
pub type Importer = Arc<dyn BlockImport<Block, Error = sp_consensus::Error> + Send + Sync>;

// Both peer imports and locally mined blocks read the current best work before committing.
// Route them through one queue so those two operations are ordered across both entry points.
#[derive(Clone)]
struct OrderedImport<I>(Arc<tokio::sync::Mutex<I>>);

#[async_trait::async_trait]
impl<I: BlockImport<Block, Error = sp_consensus::Error> + Send + Sync> BlockImport<Block>
    for OrderedImport<I>
{
    type Error = sp_consensus::Error;

    async fn check_block(
        &self,
        params: BlockCheckParams<Block>,
    ) -> Result<ImportResult, Self::Error> {
        self.0.lock().await.check_block(params).await
    }

    async fn import_block(
        &self,
        params: BlockImportParams<Block>,
    ) -> Result<ImportResult, Self::Error> {
        self.0.lock().await.import_block(params).await
    }
}

pub fn start<N: sc_network::NetworkBackend<Block, H256>>(
    mut config: Configuration,
) -> Result<TaskManager, sc_service::Error> {
    let genesis = config
        .chain_spec
        .as_storage_builder()
        .build_storage()
        .map_err(sc_service::Error::Other)?;
    let public = genesis.top.get(SCHEDULE_KEY);
    let schedule = match public {
        Some(bytes) => Schedule::from_storage(bytes).map_err(sc_service::Error::Other)?,
        None if config.chain_spec.chain_type() == sc_service::ChainType::Live => {
            return Err(sc_service::Error::Other(
                "live spec is missing the genesis ASERT schedule".into(),
            ))
        }
        None => Schedule::DEV,
    };
    if public.is_some() {
        if config
            .state_pruning
            .as_ref()
            .is_some_and(|mode| *mode != PruningMode::ArchiveAll)
        {
            return Err(sc_service::Error::Other(
                "bounty testnet requires archive state from genesis".into(),
            ));
        }
        config.state_pruning = Some(PruningMode::ArchiveAll);
        config.blocks_pruning = BlocksPruning::KeepAll;
    }
    drop(genesis);
    let executor = sc_service::new_wasm_executor::<sp_io::SubstrateHostFunctions>(&config.executor);
    let (client, backend, keys, mut tasks) =
        if config.state_pruning == Some(PruningMode::ArchiveAll) {
            // This PoW network has no height-based finality. Archive nodes can execute either history.
            let backend = Arc::new(sc_service::TFullBackend::<Block>::new(
                config.db_config(),
                u64::MAX,
            )?);
            let builder = sc_service::GenesisBlockBuilder::new(
                config.chain_spec.as_storage_builder(),
                !config.no_genesis(),
                backend.clone(),
                executor.clone(),
            )?;
            sc_service::new_full_parts_with_genesis_builder::<Block, RuntimeApi, _, _>(
                &config, None, executor, backend, builder, false,
            )?
        } else {
            sc_service::new_full_parts::<Block, RuntimeApi, _>(&config, None, executor, vec![])?
        };
    let client = Arc::new(client);
    let pool: Arc<Pool> = Arc::from(
        sc_transaction_pool::Builder::new(
            tasks.spawn_essential_handle(),
            client.clone(),
            true.into(),
        )
        .with_options(config.transaction_pool.clone())
        .with_prometheus(config.prometheus_registry())
        .build(),
    );
    let pow = VanityPow(client.clone(), schedule);
    let importer = sc_consensus_pow::PowBlockImport::new(
        client.clone(),
        client.clone(),
        pow.clone(),
        0,
        LongestChain::new(backend.clone()),
        |_, ()| async { Ok(()) },
    );
    let importer = OrderedImport(Arc::new(tokio::sync::Mutex::new(importer)));
    let import_queue = sc_consensus_pow::import_queue(
        Box::new(importer.clone()),
        None,
        pow.clone(),
        &tasks.spawn_essential_handle(),
        config.prometheus_registry(),
    )?;
    let importer: Importer = Arc::new(importer);
    let net_config = sc_network::config::FullNetworkConfiguration::<Block, H256, N>::new(
        &config.network,
        config.prometheus_registry().cloned(),
    );
    let metrics = N::register_notification_metrics(config.prometheus_registry());
    // Share the standard SDK block protocol with ordinary sync. Advertised heights only
    // guide downloads. Chainwork is always computed by the validating PoW importer.
    let provider = NetworkServiceProvider::new();
    let relay = BlockRequestHandler::new::<N>(
        provider.handle(),
        &config.protocol_id(),
        config.chain_spec.fork_id(),
        client.clone(),
        (config.network.default_peers_set.in_peers + config.network.default_peers_set.out_peers)
            as usize,
    );
    let downloader = relay.downloader.clone();
    let (network, system_rpc_tx, tx_handler_controller, sync_service, _) =
        sc_service::build_network(sc_service::BuildNetworkParams {
            config: &config,
            net_config,
            client: client.clone(),
            transaction_pool: pool.clone(),
            spawn_handle: tasks.spawn_handle(),
            spawn_essential_handle: tasks.spawn_essential_handle(),
            import_queue,
            block_announce_validator_builder: None,
            warp_sync_config: None,
            block_relay: Some(relay),
            metrics,
            gap_sync_body_policy: None,
        })?;
    tasks.spawn_handle().spawn(
        "vanity-block-requests",
        Some("networking"),
        provider.run(Arc::new(network.clone())),
    );
    tasks.spawn_handle().spawn(
        "vanity-fork-recovery",
        Some("networking"),
        recovery::run(sync_service.clone(), downloader, pow, importer.clone()),
    );
    let rpc_client = client.clone();
    let rpc_pool = pool.clone();
    let _handlers = sc_service::spawn_tasks(sc_service::SpawnTasksParams {
        network: Arc::new(network),
        client,
        keystore: keys.keystore(),
        task_manager: &mut tasks,
        transaction_pool: pool,
        rpc_builder: Box::new(move |_| {
            rpc::methods(
                rpc_client.clone(),
                rpc_pool.clone(),
                importer.clone(),
                schedule,
            )
            .map_err(|e| sc_service::Error::Other(e.to_string()))
        }),
        backend,
        system_rpc_tx,
        tx_handler_controller,
        sync_service,
        config,
        telemetry: None,
        tracing_execute_block: None,
    })?;
    Ok(tasks)
}
