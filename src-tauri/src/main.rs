//! 哪吒压缩 / NachaZip 桌面端入口。
//!
//! 应用逻辑全部位于 lib.rs（库目标），移动端（Android/iOS）构建复用同一入口；
//! 此处仅保留桌面二进制的最小 main。

fn main() {
    sayhi_zip_tauri_lib::run();
}
