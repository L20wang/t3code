use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};

#[test]
fn list_is_cold_and_calls_reuse_a_single_backend() {
    let dir = std::env::temp_dir().join(format!("lazy-mcp-test-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let catalog = dir.join("tools.json");
    let marker = dir.join("starts");
    std::fs::write(
        &catalog,
        r#"{"tools":[{"name":"echo","inputSchema":{"type":"object"}}]}"#,
    )
    .unwrap();
    let mock = r#"
        require("fs").appendFileSync("starts","1");
        let ready = false;
        require("readline").createInterface({input:process.stdin}).on("line", line => {
          const {id,method,params} = JSON.parse(line);
          if (method === "notifications/initialized") {ready=true;return}
          const result = method === "initialize" ?
            {protocolVersion:params.protocolVersion,capabilities:{tools:{}}} :
            {content:[{type:"text",text:ready ? params.arguments.input : "missing handshake"}]};
          console.log(JSON.stringify({jsonrpc:"2.0",id,result}));
        });
    "#;
    let mut child = Command::new(env!("CARGO_BIN_EXE_lazy-mcp"))
        .current_dir(&dir)
        .arg(&catalog)
        .args(["node", "-e", mock])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let mut rpc = |id: u32, method: &str, params: Value| {
        writeln!(
            input,
            "{}",
            json!({"jsonrpc":"2.0","id":id,"method":method,"params":params})
        )
        .unwrap();
        let msg: Value = serde_json::from_str(&lines.next().unwrap().unwrap()).unwrap();
        assert_eq!(msg["id"], id);
        msg["result"].clone()
    };
    rpc(1, "initialize", json!({"protocolVersion":"2025-06-18"}));
    assert_eq!(rpc(2, "tools/list", json!({}))["tools"][0]["name"], "echo");
    assert!(!marker.exists());
    for id in [3, 4] {
        let reply = rpc(
            id,
            "tools/call",
            json!({"name":"echo","arguments":{"input":"ok"}}),
        );
        assert_eq!(reply["content"][0]["text"], "ok");
    }
    drop(input);
    assert!(child.wait().unwrap().success());
    assert_eq!(std::fs::read_to_string(&marker).unwrap(), "1");
    std::fs::remove_file(marker).unwrap();
    std::fs::remove_file(catalog).unwrap();
    std::fs::remove_dir(dir).unwrap();
}
