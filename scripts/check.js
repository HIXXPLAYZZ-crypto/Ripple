/**
 * Architectural & integrity verification script (`npm run check`).
 * Confirms all core invariants before starting or deploying Ripple.
 */

import assert from 'node:assert/strict';
import { ALL_COMMANDS, commandBreakdown, resolveCommand } from '../src/commands/registry.js';
import { FEATURE_REGISTRY, availableFeatures, availablePremiumFeatures } from '../src/premium/registry.js';
import { PANEL_BUTTONS, PANEL_BUTTON_ROWS, SUGGESTED_SELECT_ID } from '../src/music/dashboard/index.js';
import { FILTER_PRESETS } from '../src/music/filters/index.js';

// 1. Commands: exactly 49 top-level, unique names & aliases
assert.equal(ALL_COMMANDS.length, 49, 'Expected 49 top-level commands');
const seenCmds = new Set();
for (const c of ALL_COMMANDS) {
  assert.ok(!seenCmds.has(c.name), `Duplicate command: ${c.name}`);
  seenCmds.add(c.name);
  for (const a of c.aliases) {
    assert.ok(!seenCmds.has(a), `Duplicate alias: ${a}`);
    seenCmds.add(a);
    assert.equal(resolveCommand(a)?.name, c.name);
  }
}
const brk = commandBreakdown();

// 2. Control Panel: exact 3x5 grid, 15 unique versioned button IDs
assert.equal(PANEL_BUTTON_ROWS.length, 3);
for (const row of PANEL_BUTTON_ROWS) assert.equal(row.length, 5);
const btnIds = new Set(PANEL_BUTTONS.map((b) => b.customId));
assert.equal(btnIds.size, 15, 'Expected 15 unique panel button IDs');
assert.ok(SUGGESTED_SELECT_ID.startsWith('ripple:v1:'));

// 3. Filters: 10 DSP presets incl. reset
assert.equal(FILTER_PRESETS.length, 10);

// 4. Premium feature registry: 53 unique features
assert.equal(FEATURE_REGISTRY.length, 53, 'Expected 53 registered features');
const featIds = new Set(FEATURE_REGISTRY.map((f) => f.id));
assert.equal(featIds.size, 53, 'Duplicate feature ID detected');

console.log(
  JSON.stringify(
    {
      ok: true,
      commands: brk,
      panelButtons: btnIds.size,
      filterPresets: FILTER_PRESETS.length,
      featuresTotal: FEATURE_REGISTRY.length,
      featuresAvailable: availableFeatures().length,
      featuresAvailablePremium: availablePremiumFeatures().length,
    },
    null,
    2,
  ),
);
