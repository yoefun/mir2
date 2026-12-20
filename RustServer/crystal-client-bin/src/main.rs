mod cli;
mod app_config;
mod shared;
mod modes;

use clap::Parser;
use std::path::PathBuf;
use app_config::{LibTestConfig,RuntimeConfig};
use crystal_client_config::ClientConfig;
use crystal_client_app::ClientOptions;

fn main() {
    let cli=cli::Cli::parse();
    let data=cli.data_dir.map(PathBuf::from).unwrap_or_else(ClientOptions::default_data);
    if cli.lib_test {
        modes::lib_test::run_lib_test(LibTestConfig{
            lib_path:cli.lib_path.map(PathBuf::from).unwrap_or_else(||data.join("Prguse.Lib")),
            lib_index:cli.lib_index,
        });
        return;
    }
    let path=cli.config.map(PathBuf::from).unwrap_or_else(ClientConfig::default_path);
    let config=ClientConfig::load_or_default(&path).unwrap_or_default();
    let server_addr=cli.server.unwrap_or(config.network.server_addr);
    let account=cli.account.or(config.account);
    let start=cli.start.or(config.character_index);
    if cli.runtime_chat {
        modes::runtime_chat::run_runtime_chat(RuntimeConfig{server_addr,account,password:cli.password,start,config_path:path.to_string_lossy().to_string()});
        return;
    }
    crystal_client_app::build_classic_app(ClientOptions{
        data_dir:data,server_addr,account,password:cli.password,start,
        map_dir:cli.map_dir.map(PathBuf::from),font_path:cli.font.map(PathBuf::from),
    }).run();
}
