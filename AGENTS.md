# ked33/Arke 工作约定

## 硬性要求：禁止在本机编译

- 本仓库的编译、链接、构建和打包只能在 GitHub 托管的 Actions runner 上进行。禁止在本机、WSL、本地容器、虚拟机或本机自托管 runner 中执行。
- 禁止运行会直接或间接编译项目的命令，包括 `cargo build`、`cargo check`、`cargo clippy`、`cargo test`、`cargo nextest`、`cargo run`、`cargo xtask`、`rustc` 和 IDE 自动构建。上游文档中的本机构建示例不适用于本仓库。
- 本机可以阅读和修改源码、检查 Git 差异、解析配置、运行无需编译的静态检查，以及检查已下载的云端产物。云端构建失败时，先查对应提交的 Actions 日志，禁止回退到本机编译。

## 构建与交付

- 推送前核对目标仓库为 `ked33/Arke`。保留上游版权、许可证和来源说明，发布功能修改前先查阅 `NOTICE` 和 `TRADEMARK.md`。
- 合并上游时检查 `.github/workflows/`，仅启用 `windows-x64-portable.yml`。上游工作流存放于 `.github/upstream-workflows/`，避免重新启用多平台构建、安装包和发布任务。
- 每次推送分支或标签均独立构建 Windows x64 Portable。只上传 `arke.exe`，由 Artifact 服务压缩一次，禁止预先打包 ZIP。
- 推送后按提交 SHA 跟踪 Actions。分别报告构建结果、产物检查和实际运行验证，未验证的部分明确说明。
