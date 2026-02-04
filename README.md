# rig-surreal

A minimal Rust example combining a SurrealDB-backed vector store with a Context7/OpenRouter agent.
It stores embedding-backed `KnowledgeSnippet`s and can persist Context7 responses via a `SaveToMemory` tool.

## Quick start
1. Export your Context7 API key:
   - Unix/macOS: `export CONTEXT7_API_KEY="sk-..."`
   - PowerShell: `$env:CONTEXT7_API_KEY = "sk-..."`
2. Build and run:
   - `cargo build --release`
   - `cargo run --release`

## How it works
- Start a local SurrealDB engine (`SurrealKv`) and select namespace `rig-surreal` / DB `test`.
- Initialize a FastEmbed model (`NomicEmbedTextV15`) and create a `SurrealVectorStore`.
- Perform a vector search for the given query against local memory.
  - If results exist, include them as agent context.
  - If none, enable Context7/MCP tools for the agent to call remote capabilities.
- The `SaveToMemory(topic, content)` `#[rig_tool]` builds embeddings for content and inserts them into SurrealDB for future retrieval.