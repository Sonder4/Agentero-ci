# Agentero Windows 本地嵌入集成

> 状态：**已落地**（代码随 0.16.10 完成），保留为设计记录。验收范围与缺口见 [change-record-2026-11-30.md](change-record-2026-11-30.md)。

## 已核对的环境和上游

- 已安装程序位于 D:/Agentero。现有 GGUF 与投影器都已在安装根下的 local-embedding/models，接管时只需校验并记录，不重新下载或复制。现有 PowerShell 启动器、模型和自定义服务配置可保留供回退。本次未读取设置文件、备份或凭据。
- 官方 llama.cpp b11474 提供 Windows x64 CPU、Vulkan 和 CUDA 12.4 资产。CPU/Vulkan 的 GitHub release SHA-256 已固定在 staging 脚本。llama.cpp 采用 MIT，随包需保留版权和许可文本。首版使用 CPU 与 Vulkan 路径，CUDA 专有运行库仍从用户既有安装或 NVIDIA 官方渠道获取。 [官方发行资产](https://github.com/ggml-org/llama.cpp/releases/tag/b11474) · [MIT 许可](https://github.com/ggml-org/llama.cpp/blob/b11474/LICENSE)
- Google 的 EmbeddingGemma 2 与 ggml-org 的固定转换修订都标为 Apache-2.0，且公开访问。文档应以这一代的具体上游许可为准，并保留源模型引用。首版安装包只装运行时，模型来自本地导入。 [Google 模型](https://huggingface.co/google/embeddinggemma-2) · [固定 GGUF 转换](https://huggingface.co/ggml-org/embeddinggemma-2-GGUF/tree/bfcd298762cc34d0357ece5ebdd31791a3a374d8)
- 采用官方 llama-server 的 OpenAI 兼容 /v1/embeddings。/health 表示进程完成初始化，激活前还要用合成英文和中文发真实请求验证模型、投影器及维度。兼容模型默认沿用模型池化；Gemma 的目标验收是 768 维。 [官方服务端说明](https://github.com/ggml-org/llama.cpp/blob/b11474/tools/server/README.md)

## 接入位置和验收契约

嵌入调用入口是桌面 recommend 的命令和设置探测。启动、选择、取消和退出属于 Host 生命周期。外部 OpenAI 兼容配置继续由 AppSettingsStore 读取。用单独的本地选择记录存已验证的内容指纹与源类型，切回外部服务复用原值。启动候选进程、完成合成探测后再写选择并交换运行时。失败或取消时保留上一份记录与进程。启动时恢复已选择项，退出时关闭子进程。绑定独立 loopback 端口，使用临时进程凭据，关闭 WebUI，不能把本地凭据用于远程覆盖。

现有 SQLite embed_cache 以 text_hash 和 model 分组，推荐结果也以 model 为 key。将本地缓存的 model key 分离为运行时修订、权重哈希、投影器哈希和实测维度组成的身份，HTTP 请求仍使用进程实际的 alias。排序前对向量维度进行一致性检查。切换模型不清除或重写历史数据库；旧模型数据仍可在切回后复用。外部模型维持原行为。

Windows x64 支持打包 CPU 以及优先尝试 Vulkan，其他平台仍使用外部服务。Windows 专用资源从 Tauri Windows 配置注入，Android、iOS、Linux、macOS 和 Windows ARM64 的安装包不含 x64 运行时。构建缓存需按官方归档校验，安装树实际资源形状由 Windows tester 复核。

Tester 使用独立 QA Vault。先用 EmbeddingGemma 2 及配对投影器验证中文和英文查询与 768 维索引，测试重启后自动恢复。再导入 Nomic Embed Text v1.5 Q4_K_M，验证即使维度相同也会分开索引。用损坏头、错误投影器和取消测试回滚。最后用独立 OpenAI 兼容测试地址验证外部配置保留，退出后验证 QA 子进程结束。

0.16.10 源码已包含内容寻址导入、Host 生命周期、设置、固定版本 Windows 资源、推荐缓存和论文语义索引。正文来源为既有 PDF 入库后的 PAPER.md，索引按每篇事务写入 Catalog。CLI、Library 和插件共用批量索引及排序实现。运行时归档和 llama.cpp MIT 许可分别校验，保留归档内的 LLVM/OpenMP 许可。安装器资源落点及两模型在合成与真实 PDF 的链路由 tester 复验。
