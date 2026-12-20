use rmcp::{
    ErrorData as McpError,
    ServerHandler, ServiceExt,
    model::{
        CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock,
        ListToolsResult, ServerCapabilities, ServerConfig,
        PaginatedRequestParams,
        JsonObject, Tool,
    },
    service::RequestContext,
    RoleServer,
};
use sentinel_incident_memory::IncidentMemory;

#[derive(Clone, Default)]
struct SentinelServer;

impl ServerHandler for SentinelServer {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_instructions("SentinelPal desktop context and incident memory")
    }

    async fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, McpError> {
        Ok(ListToolsResult::with_all_items(vec![
            Tool::new("get_active_context", "Get active desktop/window context", JsonObject::new()),
            Tool::new("read_selection", "Read selected or clipboard text", JsonObject::new()),
            Tool::new("search_incident_history", "Search local incident history", JsonObject::new()),
        ]))
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, McpError> {
        let text = match request.name.as_ref() {
            "get_active_context" => active_context(),
            "read_selection" => read_selection(),
            "search_incident_history" => {
                let query = request.arguments
                    .as_ref()
                    .and_then(|arguments| arguments.get("query"))
                    .and_then(|value| value.as_str())
                    .unwrap_or("");
                match IncidentMemory::open_default()
                    .and_then(|memory| memory.search(query, None, 10))
                {
                    Ok(matches) => serde_json::to_string(&matches).unwrap_or_else(|_| "[]".into()),
                    Err(error) => format!("Incident memory unavailable: {error}"),
                }
            }
            name => format!("Unknown SentinelPal tool: {name}"),
        };
        Ok(CallToolResult::success(vec![ContentBlock::text(text)]).into())
    }
}

#[cfg(windows)]
fn active_context() -> String {
    use sentinel_platform_api::WindowTracker;
    use sentinel_platform_win::WindowsPlatform;
    let mut platform = WindowsPlatform;
    platform.focus_context()
        .map(|context| serde_json::to_string(&context).unwrap_or_else(|_| "{}".into()))
        .unwrap_or_else(|error| format!("Active context unavailable: {error}"))
}

#[cfg(not(windows))]
fn active_context() -> String {
    use sentinel_platform_api::WindowTracker;
    use sentinel_platform_linux::LinuxPlatform;
    let mut platform = LinuxPlatform;
    platform.focus_context()
        .map(|context| serde_json::to_string(&context).unwrap_or_else(|_| "{}".into()))
        .unwrap_or_else(|error| format!("Active context unavailable: {error}"))
}

#[cfg(windows)]
fn read_selection() -> String {
    use sentinel_platform_api::SelectionReader;
    use sentinel_platform_win::WindowsPlatform;
    let mut platform = WindowsPlatform;
    platform.selected_text()
        .ok()
        .flatten()
        .unwrap_or_default()
}

#[cfg(not(windows))]
fn read_selection() -> String {
    use sentinel_platform_api::SelectionReader;
    use sentinel_platform_linux::LinuxPlatform;
    let mut platform = LinuxPlatform;
    platform.selected_text()
        .ok()
        .flatten()
        .unwrap_or_default()
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let server = SentinelServer.serve(rmcp::transport::stdio()).await?;
    server.waiting().await?;
    Ok(())
}
