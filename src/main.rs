use std::{env, sync::Arc};

use eyre::{Result, eyre};
use reqwest::{
    Client,
    header::{HeaderMap, HeaderName, HeaderValue},
};
use rig::{
    Embed,
    client::{CompletionClient, ProviderClient},
    completion::Prompt,
    embeddings::EmbeddingsBuilder,
    providers::openrouter,
    vector_store::{InsertDocuments, VectorSearchRequest, VectorStoreIndex},
};
use rig_fastembed::{EmbeddingModel, FastembedModel};
use rig_surrealdb::SurrealVectorStore;
use rmcp::{
    ServiceExt,
    transport::{
        StreamableHttpClientTransport, WorkerTransport,
        streamable_http_client::{StreamableHttpClientTransportConfig, StreamableHttpClientWorker},
    },
};
use serde::{Deserialize, Serialize};
use std::sync::OnceLock;
use surrealdb::{
    Surreal,
    engine::local::{Db, SurrealKv},
};

#[derive(Serialize, Deserialize, Debug, Clone, Embed)]
pub struct KnowledgeSnippet {
    #[embed]
    pub content: String,
    pub topic: String,
}
use rig_derive::rig_tool;

#[tokio::main]
async fn main() -> Result<()> {
    // Initialize the database connection
    let db = Surreal::new::<SurrealKv>("database").await?;
    db.use_ns("rig-surreal").use_db("test").await?;

    // Initialize an embedding model
    let fastembed_client = rig_fastembed::Client::new();
    let embedding_model = fastembed_client.embedding_model(&FastembedModel::NomicEmbedTextV15);

    // Initialize surrealdb vector store
    let vector_store = SurrealVectorStore::with_defaults(embedding_model.clone(), db.clone());
    let vector_store = Arc::new(vector_store);

    // Set static references for use in Context7 tool
    VS.set(vector_store.clone())
        .map_err(|_| eyre!("Failed to initialize VS"))?;
    EM.set(embedding_model.clone())
        .map_err(|_| eyre!("Failed to initialize EM"))?;

    // Create new MCP transport for context7 and initialize client
    let transport = create_mcp_transport();
    let mcp_client = ().serve(transport).await?;
    let mcp_peer = mcp_client.peer();
    let tools = mcp_client.list_tools(Default::default()).await?;

    // Create openrouter agent with MCP tools
    let openrouter_client = openrouter::Client::from_env();

    let query = "How do I use record references in SurrealDB (2026 syntax)? Please use Context7. I need to use for my lifting project attaching staff to courses";

    // // Search the database
    let search_query = VectorSearchRequest::builder()
        .query(query)
        .samples(3)
        .build()?;

    let results = vector_store
        .top_n::<KnowledgeSnippet>(search_query)
        .await
        .unwrap_or_default();

    // fetch the content of the top results and format them as context for the agent
    let new_context = if results.is_empty() {
        println!("No relevant local memory found.");
        "".to_string()
    } else {
        results
            .into_iter()
            .map(|(score, _, snippet)| {
                format!(
                    "[Score: {:.2}] {}: {}",
                    score, snippet.topic, snippet.content
                )
            })
            .collect::<Vec<_>>()
            .join("\n")
    };

    println!("Context {new_context}");
    println!("");

    let mut agent_builder = openrouter_client
        .agent("openai/gpt-oss-20b:free")
        .preamble("You are a funny rust architect assistant. You answer within 50 words or less. Whenever you use Context7, save the Context7 response to the database using the SaveToMemory tool in detail, do not save otherwise.")
        .tool(SaveToMemory)
        .context(&new_context)
        .default_max_depth(5); // Allow tool use up to 5 levels deep so it can use tools

    // If no relevant context was found in the local memory, enable Context7 tools for the agent to use
    if new_context.is_empty() {
        println!("Enabled Context7");
        agent_builder = agent_builder.rmcp_tools(tools.tools, mcp_peer.to_owned());
    }

    let agent = agent_builder.build();

    let answer = agent.prompt(query).await?;
    println!("Agent Answer: {}", answer);

    Ok(())
}

pub fn create_mcp_transport() -> WorkerTransport<StreamableHttpClientWorker<Client>> {
    // Inject context7 api key to headers
    let context7_api_key = env::var("CONTEXT7_API_KEY").expect("CONTEXT7_API_KEY must be set");
    let mut headers = HeaderMap::new();
    headers.insert(
        HeaderName::from_static("context7_api_key"),
        HeaderValue::try_from(context7_api_key).expect("Invalid header value"),
    );

    // Create new reqwest client with context7 api key header
    let http_client = reqwest::Client::builder()
        .default_headers(headers)
        .build()
        .expect("Failed to build HTTP client");

    StreamableHttpClientTransport::with_client(
        http_client,
        StreamableHttpClientTransportConfig::with_uri("https://mcp.context7.com/mcp"),
    )
}

static VS: OnceLock<Arc<SurrealVectorStore<Db, EmbeddingModel>>> = OnceLock::new();
static EM: OnceLock<EmbeddingModel> = OnceLock::new();

#[rig_tool(
    description = "Save knowledge to SurrealDB for future retrieval",
    required(topic, content)
)]
async fn save_to_memory(topic: String, content: String) -> Result<String, rig::tool::ToolError> {
    let vs = VS.get().expect("db init");
    let em = EM.get().expect("model init");

    let snippet = KnowledgeSnippet { topic, content };
    let embeddings = EmbeddingsBuilder::new(em.clone())
        .document(snippet)
        .map_err(|e| rig::tool::ToolError::ToolCallError(e.into()))?
        .build()
        .await
        .map_err(|e| rig::tool::ToolError::ToolCallError(e.into()))?;

    vs.insert_documents(embeddings)
        .await
        .map_err(|e| rig::tool::ToolError::ToolCallError(e.into()))?;

    Ok("Saved to memory".to_string())
}
