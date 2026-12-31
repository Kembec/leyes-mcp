//! The smallest MCP client that can ask a tool and time the answer.

use std::error::Error;
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

pub struct Client {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
    asked: u64,
}

impl Client {
    pub fn start(server: &str, data: &str) -> Result<Self, Box<dyn Error>> {
        let mut child =
            Command::new(server).args(["--data", data]).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn()?;
        let input = child.stdin.take().ok_or("no input")?;
        let output = BufReader::new(child.stdout.take().ok_or("no output")?);
        let mut client = Client { child, input, output, asked: 0 };
        client.request(
            "initialize",
            json!({"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "eval", "version": "0"}}),
        )?;
        writeln!(client.input, "{}", json!({"jsonrpc": "2.0", "method": "notifications/initialized"}))?;
        Ok(client)
    }

    fn request(&mut self, method: &str, params: Value) -> Result<Value, Box<dyn Error>> {
        self.asked += 1;
        writeln!(self.input, "{}", json!({"jsonrpc": "2.0", "id": self.asked, "method": method, "params": params}))?;
        self.input.flush()?;
        let mut line = String::new();
        if self.output.read_line(&mut line)? == 0 {
            return Err("the server closed".into());
        }
        let reply: Value = serde_json::from_str(&line)?;
        if let Some(error) = reply.get("error") {
            return Err(error.to_string().into());
        }
        Ok(reply["result"].clone())
    }

    /// Structured content of the answer, and how long the client waited for it.
    pub fn call(&mut self, tool: &str, arguments: Value) -> Result<(Value, Duration), Box<dyn Error>> {
        let from = Instant::now();
        let result = self.request("tools/call", json!({"name": tool, "arguments": arguments}))?;
        let waited = from.elapsed();
        if result["isError"] == true {
            return Err(result["content"][0]["text"].to_string().into());
        }
        Ok((result["structuredContent"].clone(), waited))
    }

    /// Resident memory of the server in KiB.
    pub fn resident(&self) -> Option<u64> {
        let out = Command::new("ps").args(["-o", "rss=", "-p", &self.child.id().to_string()]).output().ok()?;
        String::from_utf8(out.stdout).ok()?.trim().parse().ok()
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        // The server also ends on its own when its input closes.
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
