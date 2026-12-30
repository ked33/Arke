# ked33/Arke 工作约定

## 硬性要求：禁止在本机编译

- 本仓库的编译、链接、构建和打包只能在 GitHub 托管的 Actions runner 上进行。禁止在本机、WSL、本地容器、虚拟机或本机自托管 runner 中执行。
- 禁止运行会直接或间接编译项目的命令，包括 `cargo build`、`cargo check`、`cargo clippy`、`cargo test`、`cargo nextest`、`cargo run`、`cargo xtask`、`rustc` 和 IDE 自动构建。上游文档中的本机构建示例不适用于本仓库。
- 本机可以阅读和修改源码、检查 Git 差异、解析配置、运行无需编译的静态检查，以及检查已下载的云端产物。云端构建失败时，先查对应提交的 Actions 日志，禁止回退到本机编译。

## GitHub 账号与远端

- 本项目目录始终使用 GitHub 账号 `ked33`。提交和推送前核对 Git 作者、`gh api user --jq .login` 和远端，发现账号不一致时停止写入，禁止改用其他账号。
- 默认推送目标 `origin` 和 GitHub CLI 默认仓库均为 `ked33/Arke`。`upstream` 指向 `Koimsurai/Arke`，仅用于读取上游变更。
- 身份与推送偏好只写入仓库本地配置，不修改全局账号，不将凭证写入仓库。

## 构建与交付

- 保留上游版权、许可证和来源说明，发布功能修改前先查阅 `NOTICE` 和 `TRADEMARK.md`。
- 合并上游时检查 `.github/workflows/`，仅启用 `windows-x64-portable.yml`。上游工作流存放于 `.github/upstream-workflows/`，避免重新启用多平台构建、安装包和发布任务。
- 用户长期授权在现有 `windows-x64-portable.yml` 中扩展和运行自动测试，测试范围不限，无需按模块、目录或用例逐次申请授权。每次推送分支或标签时并行运行整个工作区的 Windows 自动测试与便携版构建，保留手动仅运行测试的入口。测试仍在 GitHub 托管的 runner 上执行。
- 每次推送分支或标签均独立构建 Windows x64 Portable。只上传 `arke.exe`，由 Artifact 服务压缩一次，禁止预先打包 ZIP。
- 推送后按提交 SHA 跟踪 Actions。分别报告自动测试、构建结果、产物检查和实际运行验证，未验证的部分明确说明。
