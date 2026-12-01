//! Query collection and summaries from LLVM's `Analysis/AliasAnalysisEvaluator.cpp`.

use core::fmt;
use std::collections::HashSet;

use crate::instruction::Classified::{Inst, Term};
use crate::instruction::InstructionKind::{Call, Load, Store};
use crate::instruction::TerminatorKind::{CallBr, Invoke};
use crate::r#type::TypeSlotAccess;
use crate::{AAResults, AliasResult, IrResult, ModRefInfo, ModuleBrand};

/// Counts from one invocation of LLVM's alias analysis evaluator.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AliasEvaluation {
    alias: [u64; 4],
    mod_ref: [u64; 4],
}

impl AliasEvaluation {
    /// Number of answers in this alias class. A partial offset does not
    /// change the class.
    pub fn alias_count(&self, result: AliasResult) -> u64 {
        self.alias[alias_index(result)]
    }

    /// Number of answers with this ModRef result.
    pub fn mod_ref_count(&self, result: ModRefInfo) -> u64 {
        self.mod_ref[mod_ref_index(result)]
    }
}

fn alias_index(result: AliasResult) -> usize {
    match result {
        AliasResult::No => 0,
        AliasResult::May => 1,
        AliasResult::Partial { .. } => 2,
        AliasResult::Must => 3,
    }
}

fn mod_ref_index(result: ModRefInfo) -> usize {
    match result {
        ModRefInfo::NoModRef => 0,
        ModRefInfo::Mod => 1,
        ModRefInfo::Ref => 2,
        ModRefInfo::ModRef => 3,
    }
}

/// Evaluate AA over one function using LLVM's default query set.
pub fn evaluate_aliases<B: ModuleBrand>(alias: AAResults<'_, B>) -> IrResult<AliasEvaluation> {
    evaluate(alias, MetadataQueries::Omit)
}

/// Evaluate AA with the additional decorated accesses selected by LLVM's
/// `-evaluate-aa-metadata` option.
pub fn evaluate_aliases_with_metadata<B: ModuleBrand>(
    alias: AAResults<'_, B>,
) -> IrResult<AliasEvaluation> {
    evaluate(alias, MetadataQueries::Include)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum MetadataQueries {
    Omit,
    Include,
}

fn evaluate<B: ModuleBrand>(
    alias: AAResults<'_, B>,
    metadata: MetadataQueries,
) -> IrResult<AliasEvaluation> {
    let mut seen = HashSet::new();
    let mut pointers = Vec::new();
    let mut calls = Vec::new();
    let mut loads = Vec::new();
    let mut stores = Vec::new();

    // AAEvaluator::runInternal uses (pointer, access type) in discovery order.
    // Same-size accesses with different IR types are still different entries.
    for instruction in alias
        .function()
        .basic_blocks()
        .flat_map(|block| block.instructions())
    {
        let (pointer, access_type, decorated) = match instruction.classify() {
            Inst(Load(load)) => (load.pointer(), load.loaded_ty(), &mut loads),
            Inst(Store(store)) => (store.pointer(), store.value_operand().ty(), &mut stores),
            Inst(Call(_)) | Term(Invoke(_) | CallBr(_)) => {
                calls.push(alias.memory_instruction(instruction)?);
                continue;
            }
            _ => continue,
        };
        let access = alias.memory_instruction(instruction)?;
        let location = access.location_for_access(pointer, Some(access_type));
        if seen.insert((location.pointer(), access_type.slot_trusting_same_module())) {
            pointers.push(location.without_alias_metadata());
        }
        if metadata == MetadataQueries::Include {
            decorated.push(location);
        }
    }

    let mut report = AliasEvaluation::default();
    for (index, left) in pointers.iter().enumerate() {
        for right in &pointers[..index] {
            report.alias[alias_index(alias.alias(left, right)?)] += 1;
        }
    }

    if metadata == MetadataQueries::Include {
        for load in &loads {
            for store in &stores {
                report.alias[alias_index(alias.alias(load, store)?)] += 1;
            }
        }
        for (index, left) in stores.iter().enumerate() {
            for right in &stores[..index] {
                report.alias[alias_index(alias.alias(left, right)?)] += 1;
            }
        }
    }

    for call in &calls {
        for pointer in &pointers {
            report.mod_ref[mod_ref_index(alias.mod_ref_at(call, pointer)?)] += 1;
        }
    }
    for (index, first) in calls.iter().enumerate() {
        for (other, second) in calls.iter().enumerate() {
            if index != other {
                report.mod_ref[mod_ref_index(alias.call_mod_ref(first, second)?)] += 1;
            }
        }
    }

    Ok(report)
}

impl fmt::Display for AliasEvaluation {
    // The summary and rounding rules in AAEvaluator::~AAEvaluator.
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(output, "===== Alias Analysis Evaluator Report =====")?;
        write_counts(
            output,
            &self.alias,
            CountLabels {
                empty: "Alias Analysis Evaluator Summary: No pointers!",
                total: "Total Alias Queries Performed",
                outcomes: ["no alias", "may alias", "partial alias", "must alias"],
                summary: "Alias Analysis Evaluator Pointer Alias Summary",
            },
        )?;
        write_counts(
            output,
            &self.mod_ref,
            CountLabels {
                empty: "Alias Analysis Mod/Ref Evaluator Summary: no mod/ref!",
                total: "Total ModRef Queries Performed",
                outcomes: ["no mod/ref", "mod", "ref", "mod & ref"],
                summary: "Alias Analysis Evaluator Mod/Ref Summary",
            },
        )
    }
}

struct CountLabels {
    empty: &'static str,
    total: &'static str,
    outcomes: [&'static str; 4],
    summary: &'static str,
}

fn write_counts(
    output: &mut fmt::Formatter<'_>,
    counts: &[u64; 4],
    labels: CountLabels,
) -> fmt::Result {
    let total: u128 = counts.iter().copied().map(u128::from).sum();
    if total == 0 {
        return writeln!(output, "  {}", labels.empty);
    }
    writeln!(output, "  {total} {}", labels.total)?;
    let percentages = counts.map(|count| u128::from(count) * 1000 / total);
    for ((count, label), percentage) in counts.iter().zip(labels.outcomes).zip(percentages) {
        writeln!(
            output,
            "  {count} {label} responses ({}.{}%)",
            percentage / 10,
            percentage % 10
        )?;
    }
    let [first, second, third, fourth] = percentages.map(|percentage| percentage / 10);
    writeln!(
        output,
        "  {}: {first}%/{second}%/{third}%/{fourth}%",
        labels.summary
    )
}
