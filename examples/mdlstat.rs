// Study tool (tile-bytes): one JSON line per mesh node of each binary MDL given: what each vertex carries and the bytes.
use mg_mdl::{MeshExtra, Model, NodeKind};
fn main() {
    for path in std::env::args().skip(1) {
        let data = std::fs::read(&path).unwrap();
        let m = Model::read(&data).unwrap();
        let file = std::path::Path::new(&path).file_name().unwrap().to_string_lossy().to_string();
        let nodes = m.nodes.len();
        for n in &m.nodes {
            let NodeKind::Mesh(mesh) = &n.kind else {
                println!(
                    "{}",
                    serde_json::json!({"file": file, "size": data.len(), "nodes": nodes, "node": n.name, "type": n.kind.type_name()})
                );
                continue;
            };
            let aabb = match &mesh.extra {
                MeshExtra::Aabb(e) => e.len(),
                _ => 0,
            };
            let uvs: Vec<usize> = mesh.uvs.iter().map(|u| u.len()).collect();
            println!(
                "{}",
                serde_json::json!({
                    "file": file, "size": data.len(), "nodes": nodes, "node": n.name, "type": n.kind.type_name(),
                    "verts": mesh.vertices.len(), "faces": mesh.faces.len(), "drawn": mesh.drawn.len(),
                    "normals": mesh.normals.len(), "tangents": mesh.tangents.len(), "colors": mesh.colors.len(), "uvs": uvs,
                    "aabb": aabb, "bitmap": mesh.textures[0], "material": mesh.material, "hint": mesh.renderhint,
                    "render": mesh.render, "shadow": mesh.shadow, "tilefade": mesh.tilefade,
                })
            );
        }
    }
}
