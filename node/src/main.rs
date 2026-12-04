mod pow;
mod recovery;
mod rpc;
mod service;

use sc_cli::SubstrateCli;
use vanite_runtime::OpaqueBlock;

#[derive(Debug, clap::Parser)]
#[command(mut_arg("pool_type", |arg| arg.default_value("single-state")))]
#[command(mut_arg("rpc_port", |arg| arg.default_value("9946")))]
#[command(mut_arg("port", |arg| arg.default_value("30336")))]
struct Cli {
    #[command(flatten)]
    run: sc_cli::RunCmd,
}

impl SubstrateCli for Cli {
    fn impl_name() -> String {
        "Vanite Node".into()
    }
    fn impl_version() -> String {
        env!("CARGO_PKG_VERSION").into()
    }
    fn description() -> String {
        "Vanite full node for the VanityPoW testnet".into()
    }
    fn author() -> String {
        "Vanite contributors".into()
    }
    fn support_url() -> String {
        env!("CARGO_PKG_REPOSITORY").into()
    }
    fn copyright_start_year() -> i32 {
        2026
    }
    fn load_spec(&self, id: &str) -> Result<Box<dyn sc_service::ChainSpec>, String> {
        use sc_service::GenericChainSpec;
        let spec: GenericChainSpec = match id {
            "" | "public-v3" | "testnet" => GenericChainSpec::from_json_bytes(
                &include_bytes!("../../network/public-v3.json")[..],
            )?,
            "local-v3" | "vanite-v3" => GenericChainSpec::from_json_bytes(
                &include_bytes!("../../network/local-v3.json")[..],
            )?,
            path => GenericChainSpec::from_json_file(path.into())?,
        };
        Ok(Box::new(spec))
    }
}

fn main() -> sc_cli::Result<()> {
    let cli = Cli::from_args();
    cli.create_runner(&cli.run)?
        .run_node_until_exit(|config| async move {
            match config.network.network_backend {
                sc_network::config::NetworkBackendType::Libp2p => {
                    service::start::<sc_network::NetworkWorker<OpaqueBlock, sp_core::H256>>(config)
                }
                sc_network::config::NetworkBackendType::Litep2p => {
                    service::start::<sc_network::Litep2pNetworkBackend>(config)
                }
            }
            .map_err(sc_cli::Error::Service)
        })
}
