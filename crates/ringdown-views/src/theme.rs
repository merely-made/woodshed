pub fn sheet() -> &'static str {
    r#".ringdown { box-sizing: border-box; display: flex; flex-direction: column; min-width: 0;
  font-family: sans-serif; font-size: 14px; padding: 12px 16px;
  --rd-ground:#17130e; --rd-surface:#201a12; --rd-raised:#2b2318; --rd-line:#3a3020;
  --rd-text:#ece3d2; --rd-dim:#a3937a; --rd-ready:#7fb069; --rd-connecting:#e0a64b;
  --rd-lost:#e0796a; --rd-risk:#e2493a; --rd-accent:#56b3a8;
  background-color: var(--rd-ground); color: var(--rd-text); }
.ringdown .rd-strip { display: flex; flex-wrap: wrap; align-items: center; padding-bottom: 10px; }
.ringdown .rd-lamp { border: 1px solid var(--rd-line); border-radius: 12px; padding: 4px 10px;
  margin-right: 8px; background-color: var(--rd-surface); color: var(--rd-dim); }
.ringdown .rd-lamp-ready { border: 1px solid var(--rd-ready); color: var(--rd-ready); }
.ringdown .rd-lamp-connecting { border: 1px solid var(--rd-connecting); color: var(--rd-connecting); }
.ringdown .rd-lamp-lost { border: 1px solid var(--rd-lost); color: var(--rd-lost); }
.ringdown .rd-arm { border: 1px solid var(--rd-line); border-radius: 12px; padding: 4px 12px;
  background-color: var(--rd-surface); color: var(--rd-text); }
.ringdown .rd-arm-on { border: 1px solid var(--rd-risk); color: var(--rd-risk); }
.ringdown .rd-battery { color: var(--rd-dim); margin-left: 8px; }
.ringdown .rd-tabs { display: flex; border-bottom: 1px solid var(--rd-line); margin-bottom: 10px; }
.ringdown .rd-tab { padding: 6px 14px; color: var(--rd-dim); background-color: var(--rd-ground);
  border: 0; }
.ringdown .rd-tab-on { color: var(--rd-text); border-bottom: 2px solid var(--rd-accent); }
.ringdown .rd-screen { display: flex; flex-direction: column; min-height: 0; overflow: scroll; }
.ringdown .rd-pads { display: flex; flex-wrap: wrap; }
.ringdown .rd-pad { display: flex; flex-direction: column; width: 150px; min-height: 84px;
  margin: 0 10px 10px 0; padding: 10px; border-radius: 10px; text-align: left;
  border: 1px solid var(--rd-line); background-color: var(--rd-surface); color: var(--rd-text); }
.ringdown .rd-pad-risk { border: 2px solid var(--rd-risk); }
.ringdown .rd-pad-label { font-size: 15px; }
.ringdown .rd-pad-group, .ringdown .rd-pad-route, .ringdown .rd-pad-mapping, .ringdown .rd-pad-outcome { color: var(--rd-dim); font-size: 12px; }
.ringdown .rd-pad-unavailable { color: var(--rd-connecting); font-size: 12px; }
.ringdown .rd-setups { display: flex; align-items: center; padding-bottom: 8px; }
.ringdown .rd-setup-name { padding: 0 10px; }
.ringdown .rd-heading { color: var(--rd-dim); font-size: 11px; text-transform: uppercase;
  letter-spacing: 2px; padding: 12px 0 6px; }
.ringdown .rd-line { padding: 2px 0; }
.ringdown .rd-dim { color: var(--rd-dim); }
.ringdown .rd-mono { font-family: monospace; font-size: 12px; }
.ringdown .rd-error { color: var(--rd-lost); }
.ringdown .rd-row { display: flex; flex-wrap: wrap; align-items: center; padding: 3px 0; }
.ringdown .rd-row-label { margin-right: 10px; }
.ringdown .rd-btn { border: 1px solid var(--rd-line); border-radius: 8px; padding: 4px 10px;
  margin: 0 6px 4px 0; background-color: var(--rd-raised); color: var(--rd-text); }
.ringdown .rd-on { border: 1px solid var(--rd-accent); }
.ringdown .rd-primary { border: 1px solid var(--rd-accent); color: var(--rd-accent); }
.ringdown .rd-editor { border: 1px solid var(--rd-line); border-radius: 10px; padding: 10px;
  margin-bottom: 10px; background-color: var(--rd-surface); }
.ringdown .select-list { background-color: var(--rd-ground); border: 1px solid var(--rd-line);
  min-width: 100%; z-index: 10; }
.ringdown .select-option { padding: 4px 10px; white-space: nowrap; }
.ringdown .select-option:hover, .ringdown .select-option.highlighted { background-color: var(--rd-raised); }
.ringdown .select-option.highlighted { box-shadow: inset 3px 0 0 var(--rd-accent); }
.ringdown .rd-field-row { display: flex; flex-direction: column; margin: 0 10px 6px 0; }
.ringdown .rd-field-label { color: var(--rd-dim); font-size: 12px; }
.ringdown .rd-patterns { display: flex; flex-wrap: wrap; align-items: flex-start; }
.ringdown .rd-col { display: flex; flex-direction: column; min-width: 320px; flex: 1; margin-right: 16px; }
.ringdown .rd-kit .t-btn { border: 1px solid var(--rd-line); border-radius: 6px; padding: 2px 6px;
  margin: 0 4px 4px 0; background-color: var(--rd-raised); color: var(--rd-text); }
.ringdown .rd-file { font-family: monospace; font-size: 12px; }
.ringdown .rd-warn { color: var(--rd-connecting); }
.ringdown .rd-slots { display: flex; flex-wrap: wrap; width: 492px; }
.ringdown .rd-slot { display: flex; flex-direction: column; width: 150px; min-height: 64px;
  margin: 0 10px 10px 0; padding: 8px; border-radius: 10px; text-align: left;
  border: 1px solid var(--rd-line); background-color: var(--rd-surface); color: var(--rd-text); }
.ringdown .rd-slot-on { border: 2px solid var(--rd-accent); }
.ringdown .rd-slot-number, .ringdown .rd-slot-state { color: var(--rd-dim); font-size: 12px; }
.ringdown .rd-slot-local .rd-slot-state { color: var(--rd-connecting); }
.ringdown .rd-slot-sent .rd-slot-state { color: var(--rd-ready); }
.ringdown .rd-field { min-width: 80px; padding: 3px 6px; border: 1px solid var(--rd-line);
  border-radius: 6px; background-color: var(--rd-ground); }
"#
}
