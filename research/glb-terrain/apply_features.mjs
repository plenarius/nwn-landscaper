// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later
//
// Spike: draws the roads and streams glb_to_area.py found with the editor's own tools (the MCP's draw_road, draw_stream), on
// an area the engine has, then takes view_map and look_around pictures. Run from an nwn-landscaper-web checkout's mcp/ (its
// node_modules), with LANDSCAPER_URL pointing at the engine:
//
//   node apply_features.mjs WEB_DIR AREA FEATURES.json OUT_DIR [--no-draw] [--shots shots.json]

import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { pathToFileURL } from 'node:url';

const [web, area, featuresPath, out, ...rest] = process.argv.slice(2);
const draw = !rest.includes('--no-draw');
const shotsArg = rest.indexOf('--shots');
const mcp = m => pathToFileURL(resolve(web, 'mcp', m)).href;
await import(mcp('modules.js'));
const { makeServer } = await import(mcp('serve.js'));
const { engineAt } = await import(mcp('engine.js'));
const { callTool } = await import(mcp('tools.js'));

mkdirSync(out, { recursive: true });
const { ctx } = makeServer(engineAt(process.env.LANDSCAPER_URL), { name: 'glb-import' });
const log = [];
const call = async (name, args) => {
    const r = await callTool(ctx, name, args);
    const text = r.content?.find(c => c.type === 'text')?.text ?? '';
    const images = (r.content ?? []).filter(c => c.type === 'image');
    let v = {};
    try {
        v = JSON.parse(text);
    } catch {
        v = { text };
    }
    log.push({ name, args: name.startsWith('draw') ? { ...args, anchors: `${args.anchors.length} anchors` } : args, result: v });
    return { v, images };
};
const save = (images, stem) =>
    images.forEach((im, i) => writeFileSync(join(out, `${stem}${images.length > 1 ? `_${i}` : ''}.${im.mimeType === 'image/png' ? 'png' : 'jpg'}`), Buffer.from(im.data, 'base64')));

const j = await call('join_area', { area });
console.log('joined', JSON.stringify(j.v).slice(0, 300));
const f = JSON.parse(readFileSync(featuresPath, 'utf8'));

if (draw) {
    // Streams first (a road drawn over a stream crosses it), each a dry bed painted with pebbles: Landscaper water is level, a
    // river down a slope needs steps (sections with their own level); tried below as a second pass.
    const wet = rest.includes('--wet');
    if (wet) {
    // Water down the river: each run a stream holding water at its low end's ground, drawn lowest first so each joins the one
    // below it (a step: rapids under 1 m, a fall from 1 m).
    for (const st of f.streams) {
        let ok = 0, refused = [];
        for (const run of st.wet ?? []) {
            if (run.anchors.length < 2) continue;
            const r = await call('draw_stream', { anchors: run.anchors.slice(0, 64), width: Math.max(3, st.width * 2), depth: 0.6, level: run.level, texture: 'gravelPebbles', fade: 1 });
            if (r.v.changed) ok++;
            else refused.push(r.v.error);
        }
        console.log('wet', st.length, 'm:', ok, 'runs held water,', refused.length, 'refused', refused.slice(0, 3));
    }
    }
    for (const s of wet ? [] : f.streams) {
        const anchors = s.anchors.map(({ x, y }) => ({ x, y }));
        const r = await call('draw_stream', { anchors, width: Math.max(3, s.width * 2), depth: 1, texture: 'gravelPebbles', fade: 1 });
        console.log('stream', s.length, JSON.stringify(r.v).slice(0, 200));
    }
    for (const rd of f.roads) {
        const anchors = rd.anchors.map(({ x, y }) => ({ x, y }));
        const r = await call('draw_road', { anchors, width: Math.max(2.5, rd.width * 1.6), texture: 'gravelPebbles', fade: 0.5 });
        console.log('road', rd.length, JSON.stringify(r.v).slice(0, 200));
    }
}
if (rest.includes('--refs')) {
    const refs = JSON.parse(readFileSync(rest[rest.indexOf('--refs') + 1], 'utf8'));
    for (const r of refs) console.log('ref', JSON.stringify((await call('add_reference', r)).v).slice(0, 200));
}
const m = await call('view_map', { size: 1024 });
save(m.images, 'view_map');
const n = (await call('session_info', {})).v;
const side = (n.tiles?.east ?? 16) * 10;
const shots = shotsArg >= 0
    ? JSON.parse(readFileSync(rest[shotsArg + 1], 'utf8'))
    : [
          { from: { x: side * 0.5, y: 0.5 }, to: { x: side * 0.5, y: side * 0.6 }, height: side * 0.45, fov: 60 },
          { from: { x: 0.5, y: 0.5 }, to: { x: side * 0.6, y: side * 0.6 }, height: side * 0.3, fov: 60 },
          { from: { x: side * 0.4, y: side * 0.22 }, to: { x: side * 0.36, y: side * 0.6 }, height: 12, fov: 60 },
          { from: { x: side * 0.55, y: side * 0.75 }, to: { x: side * 0.9, y: side * 0.85 }, height: 1.7, fov: 60 },
      ];
const l = await call('look_around', { shots, width: 1280, height: 800 });
save(l.images, 'look');
writeFileSync(join(out, 'apply_log.json'), JSON.stringify(log, null, 1));
// The area as the participant has it after the draws, for `landscaper export`.
try {
    const a = ctx.p.area ?? ctx.p.share?.area;
    if (a?.toJSON) writeFileSync(join(out, `${area}.drawn.json`), JSON.stringify(a.toJSON()));
} catch (err) {
    console.log('could not save the drawn area:', err.message);
}
await ctx.p.leave?.();
ctx.looker?.close?.();
process.exit(0);
