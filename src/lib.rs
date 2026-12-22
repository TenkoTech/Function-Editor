//! Function Editor is an untrusted public-widget guest. All persistence and
//! execution goes through the same versioned public services as other plugins.
use serde_json::{json, Value};
use std::sync::{Mutex, OnceLock};
wit_bindgen::generate!({ path: "wit", world: "public-widget-world", generate_all });
struct Editor;
export!(Editor);

#[derive(Default)]
struct State {
    loaded: bool, revision: String, entries: Vec<Value>, offset: usize, total: usize,
    legacy: Option<String>, legacy_count: usize, draft: Option<Value>, editable: bool,
    status: String, arguments: String, result: String, pending: Option<String>, binding: Option<String>,
    rich_text_binding: Option<String>, image_binding: Option<String>, source_binding: Option<String>, source_label: String,
    confirmation: Option<String>, history: Vec<Value>, migration: Option<Value>, import_history: Vec<Value>,
    import_loaded: bool, import_offset: usize, import_total: usize, import_next: Option<usize>,
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn denied_poll_stops_refresh_without_restarting_the_run() {
        {
            let mut s=state().lock().unwrap();
            *s=State::default();
            s.pending=Some("expired-or-revoked-handle".into());
        }
        let tree=<Editor as exports::nucleus::public_widget::widget::Guest>::on_event(
            "test".into(),json!({"type":"refresh"}).to_string()
        ).unwrap().unwrap();
        let tree:Value=serde_json::from_str(&tree).unwrap();
        assert!(tree.get("refreshAfterMs").is_none());
        let s=state().lock().unwrap();
        assert!(s.pending.is_none());
        assert!(s.status.contains("Review the canvas before running again"));
    }
    #[test]
    fn oversized_combined_input_preserves_the_previous_draft() {
        let mut s=State::default();s.draft=Some(new_draft("return value;",vec![]));s.editable=true;s.arguments="[]".into();
        let tree=handle(&mut s,json!({"type":"input","action":"body","value":"\u{0001}".repeat(64*1024)})).unwrap();
        assert_eq!(tree.as_deref(),Some(render(&s).as_str()));
        let previous=s.draft.clone();
        let error=handle(&mut s,json!({"type":"input","action":"arguments","value":"\u{0001}".repeat(64*1024)})).unwrap_err();
        assert!(error.contains("Combined draft"));assert_eq!(s.draft,previous);assert_eq!(s.arguments,"[]");
        assert!(render(&s).len()<=1024*1024);
        assert!(handle(&mut s,json!({"type":"input","action":"description","value":"x".repeat(8193)})).is_err());
        assert_eq!(s.draft,previous);
    }
    #[test]
    fn compact_writer_matches_serde_json() {
        let every_ascii:String=(0u8..=0x7f).map(char::from).collect();
        let value=json!({"z":[null,true,false,0,-7,1.5,u64::MAX,{"":every_ascii}],"a":"\"\\/\u{2028}é😀\u{7f}","k\u{0001}":{"nested":[[],{}]}});
        assert_eq!(to_json(&value),value.to_string());
        // Every escapable byte at every offset of the eight-byte scan, next to
        // multi-byte UTF-8 whose bytes must never be mistaken for escapes.
        for special in (0u8..0x20).chain([b'"',b'\\',0x7f,b'!',b']']) {
            for offset in 0..19 {
                for prefix in ["a".repeat(offset),"é".repeat(offset)] {
                    let text=format!("{prefix}{}é😀\u{2028}{}",special as char,"x".repeat(offset));
                    let value=json!({"text":text});assert_eq!(to_json(&value),value.to_string());
                }
            }
        }
        let mut s=State::default();s.draft=Some(new_draft(&every_ascii,vec!["canvas.text.read"]));s.editable=true;s.arguments="[\"\\u0000\"]".into();
        let tree:Value=serde_json::from_str(&render(&s)).unwrap();
        assert_eq!(render(&s),tree.to_string());
        assert_eq!(serde_json::from_str::<Value>(tree["restoreState"].as_str().unwrap()).unwrap()["draft"],s.draft.unwrap());
    }
}
fn state() -> &'static Mutex<State> { static STATE: OnceLock<Mutex<State>> = OnceLock::new(); STATE.get_or_init(Mutex::default) }
/// The Settings > Plugin permissions toggle (host capability label) an operation needs.
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
fn permission_label(operation: &str) -> &'static str {
    match operation {
        "functions.list"|"functions.get"|"functions.history"|"functions.migration-preview" => "Read saved function definitions",
        "functions.run-start"|"functions.run-poll"|"functions.run-cancel" => "Run functions in the isolated evaluator",
        _ if operation.starts_with("functions.") => "Create, change, and delete saved function definitions",
        _ if operation.starts_with("canvas.images.") => "Import selected images from a folder you choose into attachments",
        _ => "the matching permission",
    }
}
fn service(operation: &str, request: Value) -> Result<Value, String> {
    #[cfg(target_arch = "wasm32")]
    {
        let raw = nucleus::public_services::services::call(operation, &request.to_string()).map_err(|error| {
            if error.contains("capability denied") {format!("Turn on \u{201c}{}\u{201d} for Function Editor in Settings \u{203a} Plugin permissions.",permission_label(operation))} else {error}
        })?;
        serde_json::from_str(&raw).map_err(|_| "Invalid service response".into())
    }
    #[cfg(not(target_arch = "wasm32"))]
    { let _ = (operation, request); Err("Public services require the sandbox host".into()) }
}
fn text(value: &Value, key: &str) -> String { value.get(key).and_then(Value::as_str).unwrap_or("").into() }
fn preview(value: &str) -> String {
    let mut chars=value.chars();
    let mut result:String=chars.by_ref().take(12_000).collect();
    if chars.next().is_some(){result.push_str("\n… Preview truncated.");}
    result
}
fn reload(s: &mut State) -> Result<(), String> {
    let result = service("functions.list", json!({"offset":s.offset,"limit":50}))?;
    s.revision = text(&result,"revision"); s.entries = result["entries"].as_array().cloned().unwrap_or_default();
    s.total = result["total"].as_u64().unwrap_or(0) as usize;
    s.legacy = result["legacyRevision"].as_str().map(str::to_owned); s.legacy_count=result["legacyCount"].as_u64().unwrap_or(0) as usize;
    s.loaded = true; Ok(())
}
fn load_import_history(s: &mut State, offset: usize) -> Result<(), String> {
    let value=service("canvas.images.import-history",json!({"offset":offset,"limit":50}))?;
    s.import_history=value["receipts"].as_array().cloned().unwrap_or_default();
    s.import_offset=offset;s.import_total=value["total"].as_u64().unwrap_or(s.import_history.len() as u64) as usize;
    s.import_next=value["nextOffset"].as_u64().map(|n|n as usize);s.import_loaded=true;
    s.status="Import receipts describe retained copies and canvas outcomes. Reviewing a receipt never retries the import or deletes files.".into();
    Ok(())
}
fn new_draft(body: &str, capabilities: Vec<&str>) -> Value {
    json!({"id":"","name":"newFunction","args":["value"],"body":body,"category":"","description":"","requestedCapabilities":capabilities})
}
fn open(s: &mut State, id: &str) -> Result<(), String> {
    let value=service("functions.get",json!({"id":id}))?;
    s.revision=text(&value,"revision"); s.editable=value["editable"].as_bool().unwrap_or(true); s.draft=Some(value["entry"].clone());
    s.arguments="[]".into(); s.result.clear(); s.confirmation=None; Ok(())
}
/// Applies one event. An accepted input edit returns the tree it already
/// rendered for its transport-bound check, so the (up to 1 MiB) tree and its
/// escaped recovery state are serialized once per edit, not twice.
fn handle(s: &mut State, event: Value) -> Result<Option<String>, String> {
    if event["type"] == "host-context" {
        let binding=event["binding"].as_str().map(str::to_owned).ok_or("Missing resource binding")?;
        match event["resource"].as_str().unwrap_or("text") {
            "text"=>{s.binding=Some(binding);s.status="Selected text is bound for this editor session. It expires automatically.".into();},
            "richtext"=>{s.rich_text_binding=Some(binding);s.status="Selected text widgets are bound for conversion. Review persisted content and alignment before running.".into();},
            "images"=>{s.image_binding=Some(binding);s.status="Selected images are bound. Choose an image source folder before running.".into();},
            "image-source"=>{s.source_binding=Some(binding);s.source_label=text(&event,"label");s.status=format!("Image source selected: {}. The folder handle expires automatically.",s.source_label);},
            _=>return Err("Unsupported resource binding".into()),
        }
        return Ok(None);
    }
    if event["type"] == "input" {
        let value=text(&event,"value");
        let action=text(&event,"action");
        let limit=match action.as_str(){"name"=>128,"category"=>256,"description"=>8192,"args"=>8192,"capabilities"=>1024,_=>64*1024};
        if value.len()>limit {return Err(format!("Input exceeds the {limit}-byte field limit."));}
        let previous_draft=s.draft.clone();let previous_arguments=s.arguments.clone();
        if action=="arguments" {s.arguments=value;} else {
          let draft=s.draft.as_mut().ok_or("No function is open")?;
          match action.as_str() {
            "name"|"body"|"category"|"description" => {draft[&action]=value.into();}
            "args"|"capabilities" => {
                let values:Vec<Value>=value.split(',').map(str::trim).filter(|x|!x.is_empty()).map(|x|json!(x)).collect();
                draft[if action=="args" {"args"} else {"requestedCapabilities"}]=values.into();
            }
            _=>return Err("Unknown input".into()),
          }
        }
        // Each field can be within its own limit while escaped draft recovery
        // and the rendered tree exceed their aggregate transport bounds. Keep
        // the prior editable state instead of killing the sandbox session.
        let restore=restore_state(s);
        let tree=if restore.len()>512*1024 {None} else {Some(render_with(s,restore))};
        match tree {
            Some(tree) if tree.len()<=1024*1024-4096 => return Ok(Some(tree)),
            _ => {
                s.draft=previous_draft;s.arguments=previous_arguments;
                return Err("Combined draft exceeds the editor transport limit. The previous field value was retained.".into());
            }
        }
    }
    let action=if event["type"]=="refresh" {"poll".into()} else {text(&event,"action")};
    s.status.clear();
    match action.as_str() {
        "refresh"=>reload(s)?,
        "new"=>{s.draft=Some(new_draft("return value;",vec![]));s.editable=true;s.arguments="[null]".into();s.result.clear();},
        "text-template"=>{
            let mut draft=new_draft("const selection = api.call('canvas.text.read', {});\nreturn api.call('canvas.text.apply', { baseRevision: selection.revision, nodes: selection.nodes.map(node => ({ id: node.id, text: node.text.toUpperCase() })) });",vec!["canvas.text.read","canvas.text.write"]);
            draft["name"]=json!("uppercaseSelectedText");draft["args"]=json!([]);s.draft=Some(draft);s.editable=true;s.arguments="[]".into();
        },
        "back"=>{s.draft=None;s.history.clear();s.confirmation=None;reload(s)?;},
        "previous"=>{s.offset=s.offset.saturating_sub(50);reload(s)?;},
        "next"=>{s.offset+=50;reload(s)?;},
        "save"=>{
            if !s.editable{return Err("This imported source exceeds the editor limit. Export it to preserve the full source.".into());}
            let draft=s.draft.clone().ok_or("No draft")?;
            let result=service("functions.save",json!({"expectedRevision":s.revision,"entry":draft}))?;
            open(s,&text(&result,"id"))?;s.status="Function saved. Saving does not execute it.".into();
        },
        "delete"|"import"=>s.confirmation=Some(action),
        "dismiss"=>{s.confirmation=None;s.migration=None;},
        "migration-preview"=>{
            let plan=service("functions.migration-preview",json!({}))?;
            if plan["candidates"].as_array().is_none_or(|items|items.is_empty()) {
                s.status="No reviewed legacy definitions need migration. Customized source is never rewritten automatically.".into();
            } else {
                s.revision=text(&plan,"revision");s.migration=Some(plan);s.confirmation=Some("migrate".into());
            }
        },
        "confirm-migrate"=>{
            if s.confirmation.as_deref()!=Some("migrate"){return Err("Review the migration first".into());}
            let plan=s.migration.as_ref().ok_or("Migration preview is unavailable")?;
            let ids:Vec<Value>=plan["candidates"].as_array().ok_or("Invalid migration preview")?.iter().map(|entry|entry["id"].clone()).collect();
            service("functions.migrate",json!({"expectedRevision":s.revision,"planId":plan["planId"],"ids":ids}))?;
            s.confirmation=None;s.migration=None;reload(s)?;
            s.status="Functions migrated to public operations. Original definitions remain in library history. Review permissions and bindings before running.".into();
        },
        "confirm-delete"=>{
            if s.confirmation.as_deref()!=Some("delete"){return Err("Review the deletion first".into());}
            let draft=s.draft.as_ref().ok_or("No function")?;
            service("functions.delete",json!({"expectedRevision":s.revision,"id":draft["id"]}))?;
            s.draft=None;s.confirmation=None;reload(s)?;s.status="Function deleted. Its prior revision is retained in library history.".into();
        },
        "confirm-import"=>{
            if s.confirmation.as_deref()!=Some("import"){return Err("Review the import first".into());}
            service("functions.import-legacy",json!({"expectedRevision":s.revision,"expectedLegacyRevision":s.legacy}))?;
            s.confirmation=None;s.offset=0;reload(s)?;s.status="Legacy definitions imported. Original files remain unchanged.".into();
        },
        "export"=>{let value=service("functions.export",json!({"expectedRevision":s.revision}))?;s.status=format!("Export created: {}. Keep this export for backup or transfer.",text(&value,"exportId"));},
        "history"=>{let value=service("functions.history",json!({"offset":0,"limit":50}))?;s.history=value["revisions"].as_array().cloned().unwrap_or_default();},
        "image-history"=>load_import_history(s,0)?,
        "image-previous"=>load_import_history(s,s.import_offset.saturating_sub(50))?,
        "image-next"=>load_import_history(s,s.import_next.ok_or("No later import receipts")?)?,
        _ if action.starts_with("receipt-")=>{
            let index:usize=action[8..].parse().map_err(|_|"Invalid receipt")?;
            let receipt=s.import_history.get(index).ok_or("Missing receipt")?;
            let value=service("canvas.images.import-receipt",json!({"receiptId":receipt["receiptId"]}))?;
            s.status=preview(&serde_json::to_string_pretty(&value).map_err(|_|"Invalid receipt response")?);
        },
        "run"=>{
            if s.pending.is_some(){return Err("A function is already running".into());}
            let draft=s.draft.as_ref().ok_or("No function")?;let id=text(draft,"id");if id.is_empty(){return Err("Save the function first".into());}
            let current=service("functions.get",json!({"id":id}))?;
            if current["entry"]!=*draft || text(&current,"revision")!=s.revision {return Err("Save or reload your changes before running".into());}
            let _: Vec<Value>=serde_json::from_str(&s.arguments).map_err(|_|"Arguments must be a JSON array")?;
            let value=service("functions.run-start",json!({"id":id,"expectedRevision":s.revision,"argsJson":s.arguments,
                "binding":s.binding,"richTextBinding":s.rich_text_binding,"imageBinding":s.image_binding,"sourceBinding":s.source_binding}))?;
            s.pending=Some(text(&value,"handle"));s.result.clear();s.status="Running…".into();
            // Accepted runs consume their delegated leases. Never reuse them
            // after completion, cancellation, or an uncertain result.
            s.binding=None;s.rich_text_binding=None;s.image_binding=None;s.source_binding=None;s.source_label.clear();
        },
        "poll"=>{if let Some(handle)=s.pending.clone(){let value=service("functions.run-poll",json!({"handle":handle}))?;if value["status"]!="pending"{s.pending=None;s.result=preview(&serde_json::to_string_pretty(&value).unwrap_or_default());s.status="Run finished.".into();}}},
        "cancel"=>{if let Some(handle)=s.pending.take(){service("functions.run-cancel",json!({"handle":handle}))?;s.status="Run cancelled.".into();}},
        _ if action.starts_with("open-")=>{let i:usize=action[5..].parse().map_err(|_|"Invalid row")?;let id=text(s.entries.get(i).ok_or("Missing row")?,"id");open(s,&id)?;},
        _ if action.starts_with("restore-")=>{let i:usize=action[8..].parse().map_err(|_|"Invalid revision")?;let revision=text(s.history.get(i).ok_or("Missing revision")?,"revision");s.confirmation=Some(format!("restore:{revision}"));},
        "confirm-restore"=>{let revision=s.confirmation.as_deref().and_then(|v|v.strip_prefix("restore:")).ok_or("Review the restore first")?.to_owned();service("functions.restore",json!({"expectedRevision":s.revision,"revision":revision}))?;s.confirmation=None;s.history.clear();s.draft=None;reload(s)?;s.status="Library restored as a new revision.".into();},
        _=>return Err("Unknown editor action".into()),
    } Ok(None)
}

struct Tree { nodes: Vec<Value> }
impl Tree {
    fn add(&mut self, mut node: Value, parent: Option<usize>) -> usize {let index=self.nodes.len();node["id"]=json!(node["action"].as_str().map(|a|format!("control-{a}")).unwrap_or_else(||format!("node-{index}")));node["parent"]=json!(parent.or(Some(0)));self.nodes.push(node);index}
    fn text(&mut self,value:&str){self.add(json!({"kind":"text","text":value}),None);}
    fn row(&mut self)->usize{self.add(json!({"kind":"group","layout":"actions"}),None)}
    fn button(&mut self,label:&str,action:&str,decision:&str,parent:Option<usize>,disabled:bool){self.add(json!({"kind":"button","label":label,"action":action,"decision":decision,"disabled":disabled}),parent);}
    fn input(&mut self,label:&str,action:&str,value:&str,multiline:bool,disabled:bool){self.add(json!({"kind":"input","label":label,"action":action,"value":value,"inputType":if multiline{"textarea"}else{"text"},"disabled":disabled}),None);}
}
/// Compact JSON identical to `serde_json::to_string`, writing unescaped runs
/// in bulk. An escape-dense tree carries up to 1 MiB (each control character
/// is six bytes, seven again inside the re-escaped recovery state), and every
/// executed Wasm operation costs fuel; this measured ~25% less fuel than
/// serde_json's per-byte writer at the transport bounds.
fn to_json(value:&Value)->String {
    let mut out=Vec::new();write_json(&mut out,value);
    // Only whole UTF-8 runs and ASCII escapes are written.
    String::from_utf8(out).expect("compact JSON is UTF-8")
}
fn write_json(out:&mut Vec<u8>,value:&Value) {
    match value {
        Value::Null=>out.extend_from_slice(b"null"),
        Value::Bool(flag)=>out.extend_from_slice(if *flag{b"true"}else{b"false"}),
        Value::Number(number)=>out.extend_from_slice(number.to_string().as_bytes()),
        Value::String(text)=>write_json_str(out,text),
        Value::Array(items)=>{out.push(b'[');for(i,item)in items.iter().enumerate(){if i>0{out.push(b',');}write_json(out,item);}out.push(b']');}
        Value::Object(map)=>{out.push(b'{');for(i,(key,item))in map.iter().enumerate(){if i>0{out.push(b',');}write_json_str(out,key);out.push(b':');write_json(out,item);}out.push(b'}');}
    }
}
/// Bytes that serde_json escapes: controls, quote and backslash.
const ESCAPE:[bool;256]={let mut table=[false;256];let mut i=0;while i<0x20{table[i]=true;i+=1;}table[b'"' as usize]=true;table[b'\\' as usize]=true;table};
fn write_json_str(out:&mut Vec<u8>,value:&str) {
    const HEX:&[u8;16]=b"0123456789abcdef";
    let bytes=value.as_bytes();
    out.reserve(bytes.len()+2);out.push(b'"');
    let mut i=0;
    while i<bytes.len() {
        // Copy each unescaped run with one bulk copy, then one escape.
        let start=i;
        while i<bytes.len() && !ESCAPE[bytes[i] as usize] {i+=1;}
        out.extend_from_slice(&bytes[start..i]);
        let Some(&byte)=bytes.get(i) else {break};
        i+=1;
        match byte {
            b'"'=>out.extend_from_slice(b"\\\""),b'\\'=>out.extend_from_slice(b"\\\\"),
            b'\n'=>out.extend_from_slice(b"\\n"),b'\r'=>out.extend_from_slice(b"\\r"),b'\t'=>out.extend_from_slice(b"\\t"),
            0x08=>out.extend_from_slice(b"\\b"),0x0c=>out.extend_from_slice(b"\\f"),
            _=>out.extend_from_slice(&[b'\\',b'u',b'0',b'0',HEX[(byte>>4) as usize],HEX[(byte&15) as usize]]),
        }
    }
    out.push(b'"');
}
fn restore_state(s:&State)->String {to_json(&json!({"version":1,"draft":s.draft,"revision":s.revision,"arguments":s.arguments,"editable":s.editable}))}
fn render(s:&State)->String {render_with(s,restore_state(s))}
fn render_with(s:&State,restore:String)->String {
    let mut t=Tree{nodes:vec![json!({"id":"editor-root","parent":null,"kind":"group","layout":"column","label":"Function Editor"})]};t.text("Function Editor");
    t.text("Functions and this editor run in separate sandboxes. Saving never runs source. Grant access in Settings › Plugin permissions.");
    if !s.status.is_empty(){t.text(&preview(&s.status));}
    if let Some(confirm)=&s.confirmation {
        let (message,action)=if confirm=="delete"{("Delete this function? Its prior revision remains recoverable.","confirm-delete")}
            else if confirm=="import"{("Import the legacy JSON snapshot and replace the current library? Both current definitions and original files are retained.","confirm-import")}
            else if confirm=="migrate"{("Replace these exact legacy definitions with public API calls? Their names and descriptions are preserved; original source remains in history. This does not grant permissions or run them.","confirm-migrate")}
            else{("Restore the selected library revision? The current revision is retained.","confirm-restore")};
        t.text(message);
        if confirm=="migrate" {
            if let Some(items)=s.migration.as_ref().and_then(|plan|plan["candidates"].as_array()) {
                for item in items {
                    t.text(&text(item,"name"));t.text(&text(item,"summary"));
                    t.text(&format!("New arguments: {}. Requested capabilities: {}",item["arguments"],item["requestedCapabilities"]));
                    t.text(&text(item,"body"));
                }
            }
        }
        let row=t.row();t.button("Cancel","dismiss","negative",Some(row),false);t.button("Confirm",action,"affirmative",Some(row),false);
    } else if let Some(draft)=&s.draft {
        let disabled=!s.editable||s.pending.is_some();
        let joined=|key:&str|draft[key].as_array().map(|v|v.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", ")).unwrap_or_default();
        t.input("Name","name",&text(draft,"name"),false,disabled);t.input("Arguments","args",&joined("args"),false,disabled);
        if s.editable {t.input("Body","body",&text(draft,"body"),true,disabled);}else{t.text("This imported body exceeds 64 KiB and is preserved in full. Export the library to review it.");}
        t.input("Category","category",&text(draft,"category"),false,disabled);t.input("Description","description",&text(draft,"description"),true,disabled);
        t.input("Requested public capabilities (comma-separated)","capabilities",&joined("requestedCapabilities"),false,disabled);
        let row=t.row();t.button("Back","back","negative",Some(row),s.pending.is_some());t.button("Delete","delete","negative",Some(row),text(draft,"id").is_empty()||s.pending.is_some());t.button("Save function","save","affirmative",Some(row),disabled);
        if !text(draft,"id").is_empty() && s.editable {
            t.input("Run arguments (JSON array)","arguments",&s.arguments,true,s.pending.is_some());
            let capabilities=joined("requestedCapabilities");
            if capabilities.contains("canvas.text.") && s.binding.is_none(){t.text("Use Bind selected text before running this function.");}
            if capabilities.contains("canvas.richtext.convert") && s.rich_text_binding.is_none(){t.text("Use Bind text widgets for conversion before running this function.");}
            if capabilities.contains("canvas.images.import") {
                if s.image_binding.is_none(){t.text("Use Bind selected images before running this function.");}
                if s.source_binding.is_none(){t.text("Use Choose image source folder before running. A path typed into arguments does not grant access.");}
                else{t.text(&format!("Image source: {}",s.source_label));}
            }
            if capabilities.contains("application.layout.reset"){t.text("This function resets the saved workspace and reloads the application after a recovery backup is written.");}
            let row=t.row();t.button("Cancel run","cancel","negative",Some(row),s.pending.is_none());t.button("Run saved function","run","affirmative",Some(row),s.pending.is_some());
        }
        if !s.result.is_empty(){t.text(&s.result);}
    } else {
        let row=t.row();t.button("Refresh","refresh","negative",Some(row),false);t.button("New function","new","affirmative",Some(row),!s.loaded);t.button("Selected text example","text-template","affirmative",Some(row),!s.loaded);
        t.text(&format!("{} functions. The native library uses transactions; legacy files are import/export snapshots.",s.total));
        for (i,entry) in s.entries.iter().enumerate(){t.button(&text(entry,"name"),&format!("open-{i}"),"affirmative",None,false);}
        let row=t.row();t.button("Previous","previous","negative",Some(row),s.offset==0);t.button("Next","next","affirmative",Some(row),s.offset+50>=s.total);
        let row=t.row();t.button("Library history","history","negative",Some(row),!s.loaded);t.button("Export library","export","affirmative",Some(row),!s.loaded);
        t.button("Review function migrations","migration-preview","affirmative",None,!s.loaded);
        t.button("Image import history","image-history","affirmative",None,false);
        if s.legacy.is_some(){t.text(&format!("Legacy JSON contains {} definitions. Import is explicit and preserves the original source.",s.legacy_count));t.button("Review legacy import","import","affirmative",None,!s.loaded);}
        for(i,revision)in s.history.iter().enumerate(){t.button(&format!("Restore {} ({})",text(revision,"revision"),text(revision,"reason")),&format!("restore-{i}"),"affirmative",None,false);}
        for(i,receipt)in s.import_history.iter().enumerate(){
            t.button(&format!("Import {}: {} ({} published copies)",text(receipt,"receiptId"),text(receipt,"status"),receipt["publishedCount"]),&format!("receipt-{i}"),"affirmative",None,false);
        }
        if s.import_loaded {
            t.text(&format!("{} retained import receipts.",s.import_total));
            let row=t.row();t.button("Previous imports","image-previous","negative",Some(row),s.import_offset==0);
            t.button("Next imports","image-next","affirmative",Some(row),s.import_next.is_none());
        }
    }
    let mut tree=json!({"version":3,"nodes":t.nodes,"restoreState":restore});if s.pending.is_some(){tree["refreshAfterMs"]=json!(500);}to_json(&tree)
}
impl exports::nucleus::public_widget::widget::Guest for Editor {
    fn init(version:String)->Result<(),String>{if version!="1.0.0"{return Err("Unsupported public widget API".into());}Ok(())}
    fn render(_instance:String,props:String)->Result<String,String>{
        let mut s=state().lock().map_err(|_|"Editor unavailable")?;if !s.loaded{if let Err(error)=reload(&mut s){s.status=error;}}
        let props:Value=serde_json::from_str(&props).map_err(|_|"Invalid widget props")?;
        if let Some(raw)=props["restoreState"].as_str(){
            if raw.len()>512*1024{return Err("Draft recovery exceeds limit".into());}
            let restored:Value=serde_json::from_str(raw).map_err(|_|"Invalid saved draft")?;
            if restored["version"]!=1{return Err("Unsupported saved draft".into());}
            if restored["draft"].is_null() { s.draft=None;s.arguments.clear(); }
            else if restored["draft"].is_object(){
                s.draft=Some(restored["draft"].clone());s.revision=text(&restored,"revision");s.arguments=text(&restored,"arguments");s.editable=restored["editable"].as_bool().unwrap_or(false);
                s.status="Draft restored. Save checks that the native library revision is still current.".into();
            }
        }Ok(render(&s))
    }
    fn on_event(_instance:String,event:String)->Result<Option<String>,String>{
        if event.len()>512*1024{return Err("Event too large".into());}
        let event:Value=serde_json::from_str(&event).map_err(|_|"Invalid event")?;
        let polling=event["type"]=="refresh" || event["action"]=="poll";
        let mut s=state().lock().map_err(|_|"Editor unavailable")?;
        match handle(&mut s,event){
            Ok(Some(tree))=>return Ok(Some(tree)),
            Ok(None)=>{}
            Err(error)=>if polling {
                // An expired/revoked handle cannot become usable by polling it
                // again. Never rerun an operation whose effects may have committed.
                s.pending=None;
                s.status=format!("Run status unavailable. Review the canvas before running again. {error}");
            } else {s.status=error;},
        }
        Ok(Some(render(&s)))
    }
}
