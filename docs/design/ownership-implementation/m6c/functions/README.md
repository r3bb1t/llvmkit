# Multiple active functions in one module

Research only, based on `8d8d7715`. The [previous placement decision](../growth/lineage/paths/README.md#decision-for-review)
is approved. [Production findings](../production-findings.md) remain open.
The [consolidated proposal](../architecture.md) governs this experiment.

Investigate three different requirements independently.

1. Can an application leave many bodies unfinished, call forward declarations
   and resume in any order allowed by each body?
2. Which *simultaneous* loans can change disjoint state while keeping immediate
   publication and one authoritative graph?
3. What would actual parallel emission have to isolate or coordinate?

The evidence needed is a production path trace, ordinary and scoped downstream
programs, compiler controls, differential execution and layout and work counts.
Keep the prototype outside production. M7 remains paused.
