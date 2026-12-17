# Candidate lowering fixture

BP01-118 蠢く死霊 encodes its fanfare: all leaders take 1 damage in one
instruction. The Japanese source is the reviewed
`card-data/jp/BP01/100-199.json`, face 0, text line 0, from the
[official card page](https://shadowverse-evolve.com/cardlist/?cardno=BP01-118).
The source coordinates and metadata in the YAML are synthetic. They provide no
source admission or review evidence.
Official content remains outside the project licenses; see `LICENSING.md`.

BP08-038 uses the existing `carddb/tests/fixtures/author_entries/golden.yaml`
fixture and its documented source. The shared helper reads the expanded YAML as JSON
for Rust lowering.

`look-names.yaml` uses one synthetic card with three activated fragments to test
BP08-071's distinct-name Look selection, BP17-042's trait/literal-name groups,
and BP18-104's Look groups with a shared source-name exclusion. Source wording is
preserved in `card-data/jp/BP08/000-099.json`, `card-data/jp/BP17/000-099.json`
and `card-data/jp/BP18/100-199.json`. Costs, ability headers, card identity and
source coordinates are synthetic. BP08's later destruction and BP17's other
evolution ability are outside these fragments. The BP18 source-name exclusion
applies to both groups in this fixture; its literal second-group name differs
from the printed source name, so this matches that selection clause. This is
neither whole-card admission nor evidence of source qualification.
The Look selection tests load this fixture separately.

`observed-spine.yaml` uses one synthetic card with four activated fragments for
BP01-072/BP13-006's independent optional Spell picks (first to hand and revealed,
second to cemetery), BP04-041's short Look partition, CP03-116's optional revealed
Oracle follower to hand and arbitrary subset to the top, and BP14-066's selected
deck revelation and top/bottom ordering. The reviewed source inputs are
`card-data/jp/BP01/000-099.json`, `BP04/000-099.json`, `BP13/000-099.json`,
`BP14/000-099.json` and `CP03/100-199.json` under the same `card-data/jp` root.
Identity, costs, headers, source coordinates and the small candidate populations
are synthetic; the fragments test these combinations without admitting whole
cards or their other costs, counters and abilities. The observation tests load this fixture separately.
The shared Spell fragment uses a three-card Look instead of BP01's four or
BP13's five, and omits BP13's Forest class restriction; its small synthetic
population tests the selection/exclusion sequence rather than whole-card admission.

`search.yaml` contains BP03-002 コスモスファング's complete fanfare
fragment (face 0, text line 1), from `card-data/jp/BP03/000-099.json` and the
[official card page](https://shadowverse-evolve.com/cardlist/?cardno=BP03-002).
Its optional field destination follows Q445 recorded alongside that source.
The evolution ability is outside this fragment; source coordinates are synthetic.

`activated.yaml` contains the third-line activated ability of BP01-041
騎士王の威光 (3 PP, Act, draw one). Source: `card-data/jp/BP01/000-099.json`, from the
[BP01-041 official page](https://shadowverse-evolve.com/cardlist/?cardno=BP01-041).
This is an ability fragment with synthetic coordinates.

`spell.yaml` transcribes the second line of **SD03-005 知恵の光** from
`card-data/jp/SD03/000-099.json`
([official page](https://shadowverse-evolve.com/cardlist/?cardno=SD03-005)).
Its printed cost is 1. Only the draw body is represented; this does not admit its
Quick keyword or an entire authored card. As above, source coordinates are synthetic.
The test supplies the printed cost explicitly to the candidate compiler; D1 checks
it against the generated snapshot before accepting the Spell header. The E2E
retains Printed origin and runs the ordinary payment/resolution route unchanged.
