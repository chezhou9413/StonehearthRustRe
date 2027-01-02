# Work Steps

Original Chinese document: [WorkSteps.md](WorkSteps.md)

The work fragment below splits sawing into measuring, assembling and checking. An ordinary apprentice needs 400 steps, while a graduated carpenter skips the check after assembling and only needs 320 steps. Both only pick up three pieces of wood, and make a wooden chair when finished. Time only counts actual work, not travel.

## Declaring steps

Below is an excerpt of the `work` object in a work Def. For fetching materials, devices and output, see [work definitions](Gameplay-en.md); you can also configure [automatic assignment](Automation-en.md) at the same time.

```json
{
  "ticks": 400, "min_level": 1, "animation": "saw",
  "steps": [
    {"id": "measure", "ticks": 60, "animation": "fiddle"},
    {"id": "cut", "ticks": 260, "handler": "inspect"},
    {"id": "fit", "ticks": 80, "animation": "work"}
  ]
}
```

- `steps` can be omitted. Each step's `id` is unique within this work and not empty; `finish` is reserved. Each step's `ticks` is a positive integer; if omitted, the main work's required `ticks` is used. `animation` can be `work`, `saw` or `fiddle`; if omitted, the main work's animation is used.
- When no `handler` is specified, steps run in order. When specified, fill in the local ID of a step handler in this package. The example declares `{"id":"my_pack:inspect","target":"work_step","method":"inspect"}` in the same native Def array, and registers the function corresponding to `method` in the DLL entry table.

## Controlling execution order

`work_step` is called once each time a step with a handler finishes. `subject` is the step ID, `actor` is the hearthling ID, and `input` is the work time used by this step. `args` are, in order, the station ID or 0, the number of items delivered, whether it was automatically assigned, and the step index starting from 0.

| Operation | Last three parameters of `send(op, a, b, n)` | Result |
| --- | --- | --- |
| `WORK_GOTO` | Step ID, empty, 0 | Jumps to the specified step. Loops are allowed; the author sets the exit condition |
| `WORK_GOTO` | `"finish"`, empty, 0 | Goes straight to the main work settlement |
| `WORK_MOVE` | Decimal string of x, decimal string of z, integer y | Goes to the specified world cell, then starts the next step |
| `WORK_MOVE` | `"station"`, empty, 0 | Returns to the reserved station, or to the original work point if there is no station |
| `WORK_ABORT` | Empty, empty, 0 | Interrupts the work and discards commands from this callback |

If no move is specified, the current work point is kept. Reservations are kept while away from the station. A move needs a next step; when moving on the last step, you also need to use `WORK_GOTO` to specify an actual step. The host checks terrain, boundaries and connectivity; the work can still be interrupted along the way if paths change.

The example's `inspect` checks whether the hearthling can keep leveling up. If not, it sends `WORK_ABORT`; if already graduated, it sends `WORK_GOTO` to `finish`; other hearthlings do the check in order. After normal handling, it returns `CONTINUE`.

## Settlement and progress

Each callback is committed separately. Returning `ERROR`, aborting, or failing commit validation interrupts the work, releases reservations and returns materials from this work that haven't been used. Experience, gold and component changes that earlier steps already committed successfully are kept. Rewards that should only be given if the whole job succeeds should go in the main work callback.

Only the final `work` callback can use `WORK_PRODUCT`. After one successful settlement, materials are consumed and products are given. This callback's `subject` is the job alias, `input` is the `ticks` declared by the main work, and `args[3]` is the index of the last step executed.

After selecting a hearthling in the character panel, read `:work_step`, `work_step_index`, and the current step's `work_remaining` and `work_ticks`. After selecting a work definition, read `steps` to get the number of steps; for `FIELD step_ticks`, put the step index in `n`; `:step/0` returns the first step's ID.
