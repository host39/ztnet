//! The MCP server on stdin and stdout: one JSON-RPC message per line (MCP's stdio transport).

use serde_json::{Map, Value};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

use crate::client::Api;
use crate::error::{McpError, McpResult};
use crate::rpc::{self, Outcome, Step};
use crate::tools::{self, Plan, Read};

pub struct Bridge {
    api: Api,
}

impl Bridge {
    pub fn new(api: Api) -> Self {
        Self { api }
    }

    /// Serves stdin until it closes.
    pub async fn run(mut self) -> McpResult<()> {
        let mut lines = BufReader::new(tokio::io::stdin()).lines();
        let mut stdout = tokio::io::stdout();
        let failed = |error: std::io::Error| McpError::Internal(error.to_string());
        while let Some(line) = lines.next_line().await.map_err(failed)? {
            if line.trim().is_empty() {
                continue;
            }
            if let Some(answer) = self.line(&line).await {
                let mut text = answer.to_string();
                text.push('\n');
                stdout.write_all(text.as_bytes()).await.map_err(failed)?;
                stdout.flush().await.map_err(failed)?;
            }
        }
        Ok(())
    }

    /// The answer to one line, if any.
    pub async fn line(&mut self, line: &str) -> Option<Value> {
        let Ok(message) = serde_json::from_str::<Value>(line) else {
            return Some(rpc::unparsable());
        };
        match message {
            Value::Array(batch) => {
                let mut answers = Vec::new();
                for message in batch {
                    if let Some(answer) = self.message(message).await {
                        answers.push(answer);
                    }
                }
                (!answers.is_empty()).then_some(Value::Array(answers))
            }
            message => self.message(message).await,
        }
    }

    async fn message(&mut self, message: Value) -> Option<Value> {
        let call = match rpc::handle(message) {
            Step::Silent => return None,
            Step::Answer(answer) => return Some(answer),
            Step::Call(call) => call,
        };
        let outcome = match self.tool(&call.name, &call.arguments).await {
            Ok(data) => Outcome::Done(data),
            Err(error) => {
                if matches!(
                    error,
                    McpError::Writable(_) | McpError::Unauthorized(_) | McpError::Network(_)
                ) {
                    tracing::warn!(tool = %call.name, error = %error, "mcp.tool.failed");
                }
                Outcome::Refused(error.to_string())
            }
        };
        Some(rpc::answer(call.id, outcome))
    }

    async fn tool(&mut self, name: &str, arguments: &Value) -> McpResult<Value> {
        let tailnet = self.api.tailnet().to_owned();
        let plan = tools::plan(name, arguments, &tailnet)?
            .ok_or_else(|| McpError::Usage(format!("Unknown tool: {name}.")))?;
        match plan {
            Plan::One(read) => self.read(&read).await,
            Plan::Many(reads) => {
                let mut data = Map::new();
                for (key, read) in reads {
                    data.insert(key.to_owned(), self.read(&read).await?);
                }
                Ok(Value::Object(data))
            }
        }
    }

    async fn read(&mut self, read: &Read) -> McpResult<Value> {
        let path: Vec<&str> = read.path.iter().map(String::as_str).collect();
        let query: Vec<(&str, &str)> = read
            .query
            .iter()
            .map(|(name, value)| (*name, value.as_str()))
            .collect();
        self.api.get(&path, &query).await
    }
}
