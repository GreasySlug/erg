mod common;
use common::{
    expect_compile_failure, expect_compile_success, expect_end_with, expect_error_hints,
    expect_error_location_and_msg, expect_error_msgs, expect_success,
};
use erg_common::error::Location;

#[test]
fn exec_addition_ok() -> Result<(), ()> {
    expect_success("tests/should_ok/addition.er", 0)
}

#[test]
fn exec_advanced_type_spec() -> Result<(), ()> {
    expect_success("tests/should_ok/advanced_type_spec.er", 5)
}

#[test]
fn exec_and() -> Result<(), ()> {
    expect_success("tests/should_ok/and.er", 0)
}

#[test]
fn exec_args_expansion() -> Result<(), ()> {
    expect_success("tests/should_ok/args_expansion.er", 0)
}

#[test]
fn exec_lambda_arg() -> Result<(), ()> {
    expect_success("tests/should_ok/lambda_arg.er", 0)
}

#[test]
fn exec_list_test() -> Result<(), ()> {
    expect_success("tests/should_ok/list.er", 0)
}

#[test]
fn exec_list_member() -> Result<(), ()> {
    expect_success("tests/should_ok/list_member.er", 0)
}

#[test]
fn exec_assert_cast_ok() -> Result<(), ()> {
    expect_success("tests/should_ok/assert_cast.er", 0)
}

#[test]
fn exec_associated_types() -> Result<(), ()> {
    expect_success("tests/should_ok/associated_types.er", 0)
}

#[test]
fn exec_bump_version() -> Result<(), ()> {
    expect_compile_success("bump_version.er", 0)
}

#[test]
fn exec_block_param_scope() -> Result<(), ()> {
    // `len` is hidden on purpose
    expect_success("tests/should_ok/block_param_scope.er", 1)
}

#[test]
fn exec_match_other_value() -> Result<(), ()> {
    expect_success("tests/should_ok/match_other_value.er", 0)
}

#[test]
fn exec_if_union() -> Result<(), ()> {
    expect_success("tests/should_ok/if_union.er", 2)
}

/// Whether a union was comparable used to depend on the ids of the type variables, which
/// every compilation in the process moves on. Moved by a different number each time, so
/// that many orders of the members are met.
#[test]
fn exec_union_eq() -> Result<(), ()> {
    use erg_compiler::ty::free::{Constraint, FreeTyVar};
    for i in 0..40 {
        for _ in 0..i {
            FreeTyVar::new_unbound(1, Constraint::Uninited);
        }
        expect_success("tests/should_ok/union_eq.er", 0)?;
    }
    Ok(())
}

#[test]
fn exec_class() -> Result<(), ()> {
    expect_success("examples/class.er", 0)
}

#[test]
fn exec_class_test() -> Result<(), ()> {
    expect_success("tests/should_ok/class.er", 0)
}

#[test]
fn exec_class_attr() -> Result<(), ()> {
    expect_success("tests/should_ok/class_attr.er", 2)
}

#[test]
fn exec_closure() -> Result<(), ()> {
    expect_success("tests/should_ok/closure.er", 0)
}

#[test]
fn exec_nested_closure() -> Result<(), ()> {
    expect_success("tests/should_ok/nested_closure.er", 1)
}

#[test]
fn exec_shadow_nested() -> Result<(), ()> {
    expect_success("tests/should_ok/shadow_nested.er", 0)
}

#[test]
fn exec_coercion() -> Result<(), ()> {
    expect_success("tests/should_ok/coercion.er", 0)
}

#[test]
fn exec_context_manager() -> Result<(), ()> {
    expect_success("tests/should_ok/context_manager.er", 1)
}

#[test]
fn exec_collection() -> Result<(), ()> {
    expect_success("tests/should_ok/collection.er", 0)
}

#[test]
fn exec_comment() -> Result<(), ()> {
    expect_success("tests/should_ok/comment.er", 0)
}

#[test]
fn exec_comprehension() -> Result<(), ()> {
    expect_success("tests/should_ok/comprehension.er", 0)
}

#[test]
fn exec_comptime() -> Result<(), ()> {
    expect_success("tests/should_ok/comptime.er", 12)
}

#[test]
fn exec_poly_class() -> Result<(), ()> {
    expect_success("tests/should_ok/poly_class.er", 2)
}

#[test]
fn exec_poly_class_full() -> Result<(), ()> {
    expect_success("tests/should_ok/poly_class_full.er", 1)
}

#[test]
fn exec_poly_subsume() -> Result<(), ()> {
    expect_success("tests/should_ok/poly_subsume.er", 0)
}

#[test]
fn exec_poly_trait() -> Result<(), ()> {
    expect_success("tests/should_ok/poly_trait.er", 1)
}

#[test]
fn exec_container_class() -> Result<(), ()> {
    expect_success("tests/should_ok/container_class.er", 0)
}

#[test]
fn exec_control() -> Result<(), ()> {
    expect_success("examples/control.er", 2)
}

#[test]
fn exec_control_expr() -> Result<(), ()> {
    expect_success("tests/should_ok/control_expr.er", 3)
}

#[test]
fn exec_decimal() -> Result<(), ()> {
    expect_success("tests/should_ok/decimal.er", 0)
}

#[test]
fn exec_decl() -> Result<(), ()> {
    expect_success("tests/should_ok/decl.er", 1)
}

#[test]
fn exec_default_param() -> Result<(), ()> {
    expect_success("tests/should_ok/default_param.er", 0)
}

#[test]
fn exec_dependent() -> Result<(), ()> {
    expect_success("tests/should_ok/dependent.er", 0)
}

#[test]
fn exec_dependent_refinement() -> Result<(), ()> {
    expect_compile_success("tests/should_ok/dependent_refinement.er", 0)
}

#[test]
fn exec_dict() -> Result<(), ()> {
    expect_success("examples/dict.er", 0)
}

#[test]
fn exec_dict_test() -> Result<(), ()> {
    expect_success("tests/should_ok/dict.er", 0)
}

#[test]
fn exec_dunder() -> Result<(), ()> {
    expect_success("tests/should_ok/dunder.er", 0)
}

#[test]
fn exec_empty_check() -> Result<(), ()> {
    expect_success("tests/should_ok/dyn_type_check.er", 0)
}

#[test]
fn exec_use_ansicolor() -> Result<(), ()> {
    expect_success("examples/use_ansicolor.er", 0)
}

#[test]
fn exec_use_exception() -> Result<(), ()> {
    expect_success("examples/use_exception.er", 0)
}

#[test]
fn exec_fast_value() -> Result<(), ()> {
    expect_success("tests/should_ok/fast_value.er", 0)
}

#[test]
fn exec_fib() -> Result<(), ()> {
    expect_success("examples/fib.er", 0)
}

#[test]
fn exec_glue_patch() -> Result<(), ()> {
    expect_success("tests/should_ok/glue_patch.er", 0)
}

#[test]
fn exec_glue_patch_dispatch() -> Result<(), ()> {
    expect_success("tests/should_ok/glue_patch_dispatch.er", 3)
}

#[test]
fn exec_helloworld() -> Result<(), ()> {
    // HACK: When running the test with Windows, the exit code is 1 (the cause is unknown)
    if cfg!(windows) {
        expect_end_with("examples/helloworld.er", 0, 1)
    } else {
        expect_success("examples/helloworld.er", 0)
    }
}

#[test]
fn exec_if() -> Result<(), ()> {
    expect_success("tests/should_ok/if.er", 0)
}

#[test]
fn exec_impl() -> Result<(), ()> {
    expect_success("examples/impl.er", 0)
}

#[test]
fn exec_import() -> Result<(), ()> {
    // 2 warns: a11y
    expect_success("examples/import.er", 2)
}

#[test]
fn exec_import_cyclic() -> Result<(), ()> {
    expect_success("tests/should_ok/cyclic/import.er", 0)
}

#[test]
fn exec_import_sugar() -> Result<(), ()> {
    expect_success("tests/should_ok/import_sugar/import_sugar.er", 0)
}

#[test]
fn exec_index() -> Result<(), ()> {
    expect_success("tests/should_ok/index.er", 0)
}

#[test]
fn exec_inherit() -> Result<(), ()> {
    expect_success("tests/should_ok/inherit.er", 0)
}

#[test]
fn exec_mut_ops() -> Result<(), ()> {
    expect_success("tests/should_ok/mut_ops.er", 0)
}

#[test]
fn exec_pow() -> Result<(), ()> {
    expect_success("tests/should_ok/pow.er", 0)
}

#[test]
fn exec_ratio_literal() -> Result<(), ()> {
    expect_success("tests/should_ok/ratio_literal.er", 0)
}

#[test]
fn exec_ratio_num() -> Result<(), ()> {
    expect_success("tests/should_ok/ratio_num.er", 0)
}

#[test]
fn exec_infer_class() -> Result<(), ()> {
    expect_success("tests/should_ok/infer_class.er", 0)
}

#[test]
fn exec_infer_method() -> Result<(), ()> {
    expect_success("tests/should_ok/infer_method.er", 0)
}

#[test]
fn exec_infer_operators() -> Result<(), ()> {
    expect_success("tests/should_ok/infer_operators.er", 0)
}

#[test]
fn exec_infer_trait() -> Result<(), ()> {
    expect_success("tests/should_ok/infer_trait.er", 0)
}

#[test]
fn exec_init_del() -> Result<(), ()> {
    expect_success("examples/init_del.er", 0)
}

#[test]
fn exec_int() -> Result<(), ()> {
    expect_success("tests/should_ok/int.er", 0)
}

#[test]
fn exec_interpolation() -> Result<(), ()> {
    expect_success("tests/should_ok/interpolation.er", 0)
}

#[test]
fn exec_iterator() -> Result<(), ()> {
    expect_success("examples/iterator.er", 0)
}

#[test]
fn exec_iterator_test() -> Result<(), ()> {
    expect_success("tests/should_ok/iterator.er", 0)
}

#[test]
fn exec_long() -> Result<(), ()> {
    expect_success("tests/should_ok/long.er", 257)
}

#[test]
fn exec_magic() -> Result<(), ()> {
    expect_success("examples/magic.er", 0)
}

#[test]
fn exec_mangling() -> Result<(), ()> {
    expect_success("tests/should_ok/mangling.er", 0)
}

#[test]
fn exec_many_import() -> Result<(), ()> {
    expect_success("tests/should_ok/many_import/many_import.er", 0)
}

#[test]
fn exec_map() -> Result<(), ()> {
    expect_success("tests/should_ok/map.er", 0)
}

#[test]
fn exec_match() -> Result<(), ()> {
    expect_success("tests/should_ok/match.er", 0)
}

#[test]
fn exec_method() -> Result<(), ()> {
    expect_success("tests/should_ok/method.er", 0)
}

#[test]
fn exec_move() -> Result<(), ()> {
    expect_success("tests/should_ok/move.er", 0)
}

#[test]
fn exec_mut() -> Result<(), ()> {
    expect_success("examples/mut.er", 0)
}

#[test]
fn exec_mut_type() -> Result<(), ()> {
    expect_success("tests/should_ok/mut_type.er", 0)
}

#[test]
fn exec_str_methods() -> Result<(), ()> {
    expect_success("tests/should_ok/str_methods.er", 0)
}

#[test]
fn exec_loop_narrowing() -> Result<(), ()> {
    expect_success("tests/should_ok/loop_narrowing.er", 0)
}

#[test]
fn exec_unused_effect() -> Result<(), ()> {
    expect_success("tests/should_ok/unused_effect.er", 5)
}

#[test]
fn exec_pattern_class() -> Result<(), ()> {
    expect_success("tests/should_ok/pattern_class.er", 0)
}

#[test]
fn exec_override_type() -> Result<(), ()> {
    expect_success("tests/should_ok/override_type.er", 6)
}

#[test]
fn exec_closure_over_params() -> Result<(), ()> {
    expect_success("tests/should_ok/closure_over_params.er", 0)
}

#[test]
fn exec_method_through_class() -> Result<(), ()> {
    expect_success("tests/should_ok/method_through_class.er", 2)
}

#[test]
fn exec_and_or_narrowing() -> Result<(), ()> {
    expect_success("tests/should_ok/and_or_narrowing.er", 0)
}

#[test]
fn exec_dict_get() -> Result<(), ()> {
    expect_success("tests/should_ok/dict_get.er", 0)
}

#[test]
fn exec_assert_mut() -> Result<(), ()> {
    expect_success("tests/should_ok/assert_mut.er", 0)
}

#[test]
fn exec_mut_update() -> Result<(), ()> {
    expect_success("tests/should_ok/mut_update.er", 0)
}

#[test]
fn exec_closure_over_params_err() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/closure_over_params.er", 0, 1)
}

#[test]
fn exec_method_through_class_err() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/method_through_class.er", 0, 2)
}

#[test]
fn exec_method_without_self_err() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/method_without_self.er", 0, 3)
}

#[test]
fn exec_trait_methods_err() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/trait_methods.er", 1, 1)
}

#[test]
fn exec_and_or_narrowing_err() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/and_or_narrowing.er", 0, 2)
}

#[test]
fn exec_negative_index_err() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/negative_index.er", 0, 3)
}

#[test]
fn exec_unary_precedence() -> Result<(), ()> {
    expect_success("tests/should_ok/unary_precedence.er", 0)
}

#[test]
fn exec_cmp_narrowing_int() -> Result<(), ()> {
    expect_success("tests/should_ok/cmp_narrowing_int.er", 0)
}

#[test]
fn exec_ellipsis_value() -> Result<(), ()> {
    expect_success("tests/should_ok/ellipsis_value.er", 0)
}

#[test]
fn exec_rest_pattern() -> Result<(), ()> {
    expect_success("tests/should_ok/rest_pattern.er", 0)
}

#[test]
fn exec_recursive_branch() -> Result<(), ()> {
    expect_success("tests/should_ok/recursive_branch.er", 0)
}

#[test]
fn exec_cycle_ref() -> Result<(), ()> {
    expect_success("tests/should_ok/cycle_ref.er", 0)
}

#[test]
fn exec_mutizable() -> Result<(), ()> {
    expect_success("tests/should_ok/mutizable.er", 0)
}

#[test]
fn exec_mut_list() -> Result<(), ()> {
    expect_success("tests/should_ok/mut_list.er", 0)
}

#[test]
fn exec_mut_collection_eq() -> Result<(), ()> {
    expect_success("tests/should_ok/mut_collection_eq.er", 0)
}

#[test]
fn exec_mut_dict_insert() -> Result<(), ()> {
    expect_success("tests/should_ok/mut_dict_insert.er", 0)
}

#[test]
fn exec_max_min() -> Result<(), ()> {
    expect_success("tests/should_ok/max_min.er", 0)
}

#[test]
fn exec_mut_dict() -> Result<(), ()> {
    expect_success("tests/should_ok/mut_dict.er", 0)
}

#[test]
fn exec_mylist() -> Result<(), ()> {
    expect_success("examples/mylist.er", 0)
}

#[test]
fn exec_nested() -> Result<(), ()> {
    expect_success("tests/should_ok/nested.er", 3)
}

#[test]
fn exec_never() -> Result<(), ()> {
    expect_success("tests/should_ok/never.er", 0)
}

#[test]
fn exec_operators() -> Result<(), ()> {
    expect_success("tests/should_ok/operators.er", 0)
}

#[test]
fn exec_either() -> Result<(), ()> {
    expect_success("tests/should_ok/either.er", 0)
}

#[test]
fn exec_option_mut() -> Result<(), ()> {
    expect_success("tests/should_ok/option_mut.er", 0)
}

#[test]
fn exec_option_result() -> Result<(), ()> {
    expect_success("tests/should_ok/option_result.er", 0)
}

#[test]
fn exec_or() -> Result<(), ()> {
    expect_success("tests/should_ok/or.er", 0)
}

#[test]
fn exec_panic_type() -> Result<(), ()> {
    expect_success("tests/should_ok/panic_type.er", 0)
}

#[test]
fn exec_patch() -> Result<(), ()> {
    expect_success("examples/patch.er", 0)
}

#[test]
fn exec_pattern() -> Result<(), ()> {
    expect_success("tests/should_ok/pattern.er", 0)
}

#[test]
fn exec_poly_type_spec() -> Result<(), ()> {
    expect_success("tests/should_ok/poly_type_spec.er", 0)
}

#[test]
fn exec_comptime_type_func() -> Result<(), ()> {
    expect_success("tests/should_ok/comptime_type_func.er", 0)
}

#[test]
fn exec_const_func() -> Result<(), ()> {
    expect_success("tests/should_ok/const_func.er", 0)
}

#[test]
fn exec_const_op() -> Result<(), ()> {
    expect_success("tests/should_ok/const_op.er", 0)
}

#[test]
fn exec_const_phase5() -> Result<(), ()> {
    expect_success("tests/should_ok/const_phase5.er", 0)
}

#[test]
fn exec_const_recursive() -> Result<(), ()> {
    expect_success("tests/should_ok/const_recursive.er", 0)
}

#[test]
fn exec_const_cache() -> Result<(), ()> {
    expect_success("tests/should_ok/const_cache/const_cache.er", 0)
}

#[test]
fn exec_const_match() -> Result<(), ()> {
    expect_success("tests/should_ok/const_match.er", 0)
}

#[test]
fn exec_const_method() -> Result<(), ()> {
    expect_success("tests/should_ok/const_method.er", 0)
}

#[test]
fn exec_const_ratio() -> Result<(), ()> {
    expect_success("tests/should_ok/const_ratio.er", 0)
}

#[test]
fn exec_const_kw_args() -> Result<(), ()> {
    expect_success("tests/should_ok/const_kw_args.er", 0)
}

#[test]
fn exec_const_wide_int() -> Result<(), ()> {
    expect_success("tests/should_ok/const_wide_int.er", 0)
}

#[test]
fn exec_const_class_op() -> Result<(), ()> {
    expect_success("tests/should_ok/const_class_op.er", 0)
}

#[test]
fn exec_patch_qualified() -> Result<(), ()> {
    expect_success("tests/should_ok/patch_qualified.er", 0)
}

#[test]
fn exec_patch_del() -> Result<(), ()> {
    expect_success("tests/should_ok/patch_del.er", 0)
}

#[test]
fn exec_mut_composite_type() -> Result<(), ()> {
    expect_success("tests/should_ok/mut_composite_type.er", 0)
}

#[test]
fn exec_mut_composite_class() -> Result<(), ()> {
    expect_success("tests/should_ok/mut_composite_class.er", 0)
}

#[test]
fn exec_mut_refinement() -> Result<(), ()> {
    expect_success("tests/should_ok/mut_refinement.er", 0)
}

#[test]
fn exec_mut_set_method() -> Result<(), ()> {
    expect_success("tests/should_ok/mut_set_method.er", 0)
}

#[test]
fn exec_mut_set_len() -> Result<(), ()> {
    expect_success("tests/should_ok/mut_set_len.er", 0)
}

#[test]
fn exec_fizzbuzz() -> Result<(), ()> {
    expect_success("tests/should_ok/fizzbuzz.er", 0)
}

#[test]
fn exec_helper_in_branch() -> Result<(), ()> {
    expect_success("tests/should_ok/helper_in_branch.er", 0)
}

#[test]
fn exec_pyimport_builtin() -> Result<(), ()> {
    expect_success("tests/should_ok/pyimport_builtin.er", 0)
}

#[test]
fn exec_mut_conversion() -> Result<(), ()> {
    expect_success("tests/should_ok/mut_conversion.er", 0)
}

#[test]
fn exec_match_collection() -> Result<(), ()> {
    expect_success("tests/should_ok/match_collection.er", 0)
}

#[test]
fn exec_method_value() -> Result<(), ()> {
    expect_success("tests/should_ok/method_value.er", 0)
}

#[test]
fn exec_mut_pattern() -> Result<(), ()> {
    expect_success("tests/should_ok/mut_pattern.er", 0)
}

#[test]
fn exec_mut_variance() -> Result<(), ()> {
    expect_success("tests/should_ok/mut_variance.er", 0)
}

#[test]
fn exec_mut_cast() -> Result<(), ()> {
    expect_success("tests/should_ok/mut_cast.er", 0)
}

#[test]
fn exec_cast_var() -> Result<(), ()> {
    expect_success("tests/should_ok/cast_var.er", 0)
}

#[test]
fn exec_recursive_multi_arm() -> Result<(), ()> {
    expect_success("tests/should_ok/recursive_multi_arm.er", 0)
}

#[test]
fn exec_refinement_arith() -> Result<(), ()> {
    expect_success("tests/should_ok/refinement_arith.er", 0)
}

#[test]
fn exec_pyimport_test() -> Result<(), ()> {
    expect_success("tests/should_ok/pyimport.er", 2)
}

/// Type-checks a representative sample of the `lib/pystd` declaration files.
/// Compile-only: the point is to validate the `.d.er` declarations themselves,
/// not to run the Python modules they describe.
#[test]
fn exec_pystd_decls() -> Result<(), ()> {
    expect_compile_success("tests/should_ok/pystd_decls.er", 0)
}

#[test]
fn exec_builtin_modules() -> Result<(), ()> {
    expect_success("tests/should_ok/builtin_modules.er", 0)
}

#[test]
fn exec_quantified() -> Result<(), ()> {
    expect_success("examples/quantified.er", 1)
}

#[test]
fn exec_type_app() -> Result<(), ()> {
    expect_success("tests/should_ok/type_app.er", 0)
}

#[test]
fn exec_raw_ident() -> Result<(), ()> {
    expect_success("examples/raw_ident.er", 1)
}

#[test]
fn exec_float() -> Result<(), ()> {
    expect_success("tests/should_ok/float.er", 0)
}

#[test]
fn exec_num_compare() -> Result<(), ()> {
    expect_success("tests/should_ok/num_compare.er", 0)
}

#[test]
fn exec_ratio() -> Result<(), ()> {
    expect_success("tests/should_ok/ratio.er", 0)
}

#[test]
fn exec_rec() -> Result<(), ()> {
    expect_success("tests/should_ok/rec.er", 0)
}

#[test]
fn exec_record() -> Result<(), ()> {
    expect_success("examples/record.er", 0)
}

#[test]
fn exec_record_err() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/record.er", 0, 2)
}

#[test]
fn exec_recursive_class() -> Result<(), ()> {
    expect_success("tests/should_ok/recursive_class.er", 0)
}

#[test]
fn exec_refinement() -> Result<(), ()> {
    expect_success("tests/should_ok/refinement.er", 0)
}

#[test]
fn exec_refinement_class() -> Result<(), ()> {
    expect_success("tests/should_ok/refinement_class.er", 0)
}

#[test]
fn exec_return() -> Result<(), ()> {
    expect_success("tests/should_ok/return.er", 0)
}

#[test]
fn exec_self_reference() -> Result<(), ()> {
    expect_success("tests/should_ok/self_reference.er", 0)
}

#[test]
fn exec_self_type() -> Result<(), ()> {
    expect_success("tests/should_ok/self_type.er", 0)
}

#[test]
fn exec_set_type() -> Result<(), ()> {
    expect_success("tests/should_ok/set_type.er", 0)
}

#[test]
fn exec_slice() -> Result<(), ()> {
    expect_success("tests/should_ok/slice.er", 0)
}

#[test]
fn exec_star_expr() -> Result<(), ()> {
    expect_success("tests/should_ok/star_expr.er", 0)
}

#[test]
fn exec_structural_example() -> Result<(), ()> {
    expect_success("examples/structural.er", 0)
}

#[test]
fn exec_structural() -> Result<(), ()> {
    expect_success("tests/should_ok/structural.er", 0)
}

#[test]
fn exec_structural_alias() -> Result<(), ()> {
    expect_success("tests/should_ok/structural_alias.er", 0)
}

#[test]
fn exec_structural_disambiguation() -> Result<(), ()> {
    expect_success("tests/should_ok/structural_disambiguation.er", 0)
}

#[test]
fn exec_structural_trait() -> Result<(), ()> {
    expect_success("tests/should_ok/structural_trait.er", 0)
}

#[test]
fn exec_structural_subtyping() -> Result<(), ()> {
    expect_success("tests/should_ok/structural_subtyping.er", 0)
}

#[test]
fn exec_trait_op_requirement() -> Result<(), ()> {
    expect_success("tests/should_ok/trait_op_requirement.er", 0)
}

#[test]
fn exec_subtyping() -> Result<(), ()> {
    expect_success("tests/should_ok/subtyping.er", 0)
}

#[test]
fn exec_sym_op() -> Result<(), ()> {
    expect_success("tests/should_ok/sym_op.er", 0)
}

#[test]
fn exec_trait() -> Result<(), ()> {
    expect_success("examples/trait.er", 0)
}

#[test]
fn exec_tuple() -> Result<(), ()> {
    expect_success("examples/tuple.er", 0)
}

#[test]
fn exec_tuple_test() -> Result<(), ()> {
    expect_success("tests/should_ok/tuple.er", 0)
}

#[test]
fn exec_list_in_list() -> Result<(), ()> {
    expect_success("tests/should_ok/list_in_list.er", 0)
}

#[test]
fn exec_tuple_ord() -> Result<(), ()> {
    expect_success("tests/should_ok/tuple_ord.er", 0)
}

#[test]
fn exec_try_op() -> Result<(), ()> {
    expect_success("tests/should_ok/try_op.er", 1)
}

#[test]
fn exec_try_op_panic() -> Result<(), ()> {
    expect_end_with("tests/should_ok/try_op_panic.er", 0, 1)
}

#[test]
fn exec_untyped_pyimport() -> Result<(), ()> {
    expect_success("tests/should_ok/untyped_pyimport.er", 0)
}

#[test]
fn exec_unwrap() -> Result<(), ()> {
    expect_success("tests/should_ok/unwrap.er", 0)
}

#[test]
fn exec_unwrap_panic() -> Result<(), ()> {
    expect_end_with("tests/should_ok/unwrap_panic.er", 0, 1)
}

#[test]
fn exec_use_unit() -> Result<(), ()> {
    expect_success("examples/use_unit.er", 0)
}

#[test]
fn exec_unit_test() -> Result<(), ()> {
    expect_success("examples/unit_test.er", 0)
}

#[test]
fn exec_unpack() -> Result<(), ()> {
    expect_success("examples/unpack.er", 0)
}

#[test]
fn exec_unused_import() -> Result<(), ()> {
    expect_success("tests/should_ok/many_import/unused_import.er", 2)
}

#[test]
fn exec_use_itertools() -> Result<(), ()> {
    expect_success("tests/should_ok/use_itertools.er", 0)
}

#[test]
fn exec_use_py() -> Result<(), ()> {
    expect_success("examples/use_py.er", 0)
}

#[test]
fn exec_var_args() -> Result<(), ()> {
    expect_success("tests/should_ok/var_args.er", 0)
}

#[test]
fn exec_var_kwargs() -> Result<(), ()> {
    expect_success("tests/should_ok/var_kwargs.er", 0)
}

#[test]
fn exec_with() -> Result<(), ()> {
    expect_success("examples/with.er", 0)
}

#[test]
fn exec_addition_err() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/addition.er", 3, 9)
}

#[test]
fn exec_advanced_type_spec_err() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/advanced_type_spec.er", 0, 1)
}

#[test]
fn exec_either_err() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/either.er", 5, 5)
}

#[test]
fn exec_option_mut_err() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/option_mut.er", 1, 3)
}

#[test]
fn exec_option_result_err() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/option_result.er", 4, 4)
}

#[test]
fn exec_panic_type_err() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/panic_type.er", 3, 3)
}

#[test]
fn exec_args() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/args.er", 0, 20)
}

#[test]
fn exec_args_expansion_err() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/args_expansion.er", 0, 4)
}

#[test]
fn exec_list_err() -> Result<(), ()> {
    expect_compile_failure("examples/list.er", 0, 1)
}

#[test]
fn exec_list_length_err() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/list_length.er", 0, 2)
}

#[test]
fn exec_set_length_err() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/set_length.er", 0, 2)
}

#[test]
fn exec_list_member_err() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/list_member.er", 0, 3)
}

#[test]
fn exec_and_err() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/and.er", 0, 1)
}

#[test]
fn exec_as() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/as.er", 0, 6)
}

#[test]
fn exec_assert_cast() -> Result<(), ()> {
    expect_compile_failure("examples/assert_cast.er", 0, 3)
}

#[test]
fn exec_assert_cast_err() -> Result<(), ()> {
    expect_end_with("tests/should_err/assert_cast.er", 0, 1)
}

#[test]
fn exec_class_attr_err() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/class_attr.er", 1, 2)
}

#[test]
fn exec_coercion_err() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/coercion.er", 0, 1)
}

#[test]
fn exec_collection_err() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/collection.er", 1, 5)
}

#[test]
fn exec_cyclic_type_def_err() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/cyclic_type_def.er", 0, 5)
}

#[test]
fn exec_decl_err() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/decl.er", 1, 2)
}

#[test]
fn exec_default_param_err() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/default_param.er", 0, 8)
}

#[test]
fn exec_dependent_err() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/dependent.er", 0, 5)
}

#[test]
fn exec_dict_err() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/dict.er", 0, 5)
}

#[test]
fn exec_err_import() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/err_import.er", 3, 9)
}

#[test]
fn exec_glue_patch_err() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/glue_patch.er", 0, 2)
}

#[test]
fn exec_tests_impl() -> Result<(), ()> {
    expect_success("tests/should_ok/impl.er", 0)
}

#[test]
fn exec_overloaded_operator() -> Result<(), ()> {
    expect_success("tests/should_ok/overloaded_operator.er", 0)
}

#[test]
fn exec_impl_err() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/impl.er", 0, 2)
}

#[test]
fn exec_import_err() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/import.er", 0, 2)
}

#[test]
fn exec_import_cyclic_err() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/cyclic/import.er", 0, 1)
}

#[test]
fn exec_import_cyclic_main_err() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/cyclic_main/main.er", 0, 1)
}

#[test]
fn exec_import_cyclic_eager_err() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/cyclic_eager/import.er", 0, 5)
}

#[test]
fn exec_import_cyclic_indirect_err() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/cyclic_indirect/import.er", 0, 8)
}

#[test]
fn exec_import_cyclic_callback_err() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/cyclic_callback/import.er", 0, 13)
}

#[test]
fn exec_import_cyclic_var_err() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/cyclic_var/import.er", 0, 3)
}

#[test]
fn exec_incomplete_typespec() -> Result<(), ()> {
    // TODO: errs: 2
    expect_compile_failure("tests/should_err/incomplete_typespec.er", 0, 3)
}

#[test]
fn exec_infer_fn_err() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/infer_fn.er", 2, 5)
}

#[test]
fn exec_infer_operators_err() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/infer_operators.er", 0, 6)
}

#[test]
fn exec_infer_union_array() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/infer_union_array.er", 2, 1)
}

#[test]
fn exec_inherit_err() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/inherit.er", 0, 1)
}

#[test]
fn exec_init_del_err() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/init_del.er", 0, 1)
}

#[test]
fn exec_invalid_interpol() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/invalid_interpol.er", 0, 2)
}

#[test]
fn exec_invalid_param() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/invalid_param.er", 0, 3)
}

#[test]
fn exec_move_check() -> Result<(), ()> {
    expect_compile_failure("examples/move_check.er", 0, 1)
}

#[test]
fn exec_or_err() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/or.er", 0, 1)
}

#[test]
fn exec_poly_subsume_err() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/poly_subsume.er", 0, 4)
}

#[test]
fn exec_compare_failure_err() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/compare_failure.er", 0, 1)
}

#[test]
fn exec_decl_not_function_err() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/decl_not_function.er", 0, 1)
}

#[test]
fn exec_override_type_err() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/override_type.er", 10, 4)
}

#[test]
fn exec_subsume_class_err() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/subsume_class.er", 0, 4)
}

#[test]
fn exec_poly_trait_err() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/poly_trait.er", 0, 3)
}

#[test]
fn exec_poly_type_spec_err() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/poly_type_spec.er", 0, 3)
}

#[test]
fn exec_pyimport() -> Result<(), ()> {
    if cfg!(unix) {
        expect_end_with("examples/pyimport.er", 8, 111)
    } else {
        expect_compile_failure("examples/pyimport.er", 8, 1)
    }
}

#[test]
fn exec_pyimport_err() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/pyimport.er", 0, 2)
}

#[test]
fn exec_ratio_mismatch_err() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/ratio_mismatch.er", 0, 6)
}

#[test]
fn exec_recursive_const_err() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/recursive_const.er", 0, 3)
}

#[test]
fn exec_const_nonconst_call_err() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/const_nonconst_call.er", 1, 1)
}

#[test]
fn exec_const_op_err() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/const_op.er", 5, 5)
}

#[test]
fn exec_const_ambiguous_op_err() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/const_ambiguous_op.er", 0, 1)
}

#[test]
fn exec_type_spec_hint2_err() -> Result<(), ()> {
    expect_error_hints(
        "tests/should_err/type_spec_hint2.er",
        vec![
            None,
            Some("for a pair of Int and Str, write (Int, Str) (a tuple) or {Int: Str} (a dict)"),
            None,
            Some("Do you mean `Int or Str`?"),
            Some(
                "t is a variable; a type is a constant, so define it with an uppercase name (`T = ...`)",
            ),
            Some(
                "T is a trait; a class does not inherit a trait but implements it (`U = Class {...}, Impl := T`)",
            ),
            Some("add the `@Inheritable` decorator to the definition of C"),
        ],
    )
}

/// What a newcomer writes out of habit: each error says what to write instead.
#[test]
fn exec_foreign_keyword_err() -> Result<(), ()> {
    expect_error_hints(
        "tests/should_err/foreign_keyword.er",
        vec![
            Some(
                "Erg has no `def`: define a function as `f x = x + 1` (a procedure, which may have side effects, as `p! x = ...`)",
            ),
            Some("Erg has no `class` statement: define a class as `C = Class {x = Int}`"),
            Some("Erg has no `lambda`: write an anonymous function as `x -> x + 1`"),
            Some("`'...'` is a name (an identifier), not a string: write the string as `\"abc\"`"),
            Some("Do you mean `p!`?"),
            Some("`len` is a function, not a method: write `len(...)`"),
            Some("`len` is a function, not a method: write `len(...)`"),
            None,
            Some(
                "the value of a variable does not change once it is defined. Use another name, or an object that can be changed later (define `x = !0`, update it with `x.update! n -> n + 1`)",
            ),
            Some(
                "this argument is a block, passed as a function that takes no argument (it is evaluated only when needed): write `do 1`, or `do:` with the block indented on the next lines",
            ),
            Some(
                "define it with a leading `.` (`.x`) to make it accessible from outside; inside the class that defines it, it is `self::x`",
            ),
            Some(
                "the type of this expression is not known yet, so it has no attributes to look up: state its type (`x: T` for a parameter)",
            ),
            None,
            None,
            None,
        ],
    )
}

/// The same file: what the errors say, and how they name things (`add`, not the HIR
/// of it with the type of every node).
#[test]
fn exec_foreign_keyword_err_msg() -> Result<(), ()> {
    expect_error_msgs(
        "tests/should_err/foreign_keyword.er",
        vec![
            (5, "List(Nat, 3) object has no attribute len"),
            (
                7,
                "index 3 is out of range: there are 3 elements, so the indices are 0 to 2",
            ),
            (10, "x is a private variable"),
            (
                11,
                "cannot access attribute foo of an object whose type is not known",
            ),
            (12, "missing 1 argument for add: b (2nd param)"),
            (
                13,
                "too many arguments for add: it takes 2, but 3 were passed",
            ),
            (14, "the type of add::b (the 2nd argument) is mismatched"),
        ],
    )
}

#[test]
fn exec_syntax_hint_err() -> Result<(), ()> {
    expect_error_hints(
        "tests/should_err/syntax_hint.er",
        vec![
            Some(
                "`=` defines a variable; it does not change an object. Give the attribute a mutable type, in a class whose name ends in `!` (`C! = Class {.x = Int!}`), and update it in place: `obj.x.update! _ -> ...`",
            ),
            Some(
                "`=` defines a variable; it does not change an object. In a mutable list (`xs = ![1, 2]`), update an element in place: `xs.update_nth! 0, _ -> ...`",
            ),
            Some(
                "a line is indented only when it belongs to a block, and a block starts after a line that ends in `=`, `->`, `=>` or `:`",
            ),
        ],
    )
}

#[test]
fn exec_syntax_hint_lex_err() -> Result<(), ()> {
    expect_error_hints(
        "tests/should_err/syntax_hint_lex.er",
        vec![
            Some(
                "a variable is never assigned twice. Make the object mutable (`a = !0`) and update it in place: `a.update! n -> n + 1`",
            ),
            Some(
                "a variable is never assigned twice. Make the object mutable (`a = !0`) and update it in place: `a.update! n -> n - 1`",
            ),
            Some(
                "a variable is never assigned twice. Make the object mutable (`a = !0`) and update it in place: `a.update! n -> n * 1`",
            ),
        ],
    )
}

#[test]
fn exec_unclosed_str_err() -> Result<(), ()> {
    expect_error_hints(
        "tests/should_err/unclosed_str.er",
        vec![Some(
            "write a line break inside a string as `\\n`; enclose a string of several lines in `\"\"\"`",
        )],
    )
}

#[test]
fn exec_effect_hint_err() -> Result<(), ()> {
    expect_error_hints(
        "tests/should_err/effect_hint.er",
        vec![Some(
            "a function may not cause side effects. If they are intended, make it a procedure by adding `!` to its name (`h! x = ...`); in a block, use `do!` and `=>` in place of `do` and `->`",
        )],
    )
}

/// Every piece of code the hints suggest compiles and runs.
#[test]
fn exec_foreign_keyword() -> Result<(), ()> {
    expect_success("tests/should_ok/foreign_keyword.er", 0)
}

#[test]
fn exec_ambiguous_patch_err() -> Result<(), ()> {
    expect_error_hints(
        "tests/should_err/ambiguous_patch.er",
        vec![Some("call it through the patch: P1.foo(...), P2.foo(...)")],
    )
}

#[test]
fn exec_mut_composite_type_err() -> Result<(), ()> {
    expect_error_hints(
        "tests/should_err/mut_composite_type.er",
        vec![
            None,
            Some("Do you mean `{x = Int!}`?"),
            Some("Do you mean `{I: Int! | I > 0}`?"),
        ],
    )
}

#[test]
fn exec_if_union_err() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/if_union.er", 5, 5)
}

#[test]
fn exec_method_value_err() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/method_value.er", 0, 3)
}

#[test]
fn exec_mut_conversion_err() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/mut_conversion.er", 0, 4)
}

#[test]
fn exec_mut_conversion_move_err() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/mut_conversion_move.er", 0, 1)
}

#[test]
fn exec_mut_variance_err() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/mut_variance.er", 5, 15)
}

#[test]
fn exec_mut_set_method_err() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/mut_set_method.er", 0, 2)
}

#[test]
fn exec_patch_base_err() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/patch_base.er", 0, 1)
}

#[test]
fn exec_mut_enum_type_err() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/mut_enum_type.er", 1, 2)
}

#[test]
fn exec_postfix_mutate_err() -> Result<(), ()> {
    expect_error_hints(
        "tests/should_err/postfix_mutate.er",
        vec![
            Some("Do you mean `![1, 2]`?"),
            Some("Do you mean `!{1, 2}`?"),
            Some("Do you mean `![1, 2]`?"),
        ],
    )
}

#[test]
fn exec_patch_del_err() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/patch_del.er", 0, 2)
}

#[test]
fn exec_type_spec_hint_err() -> Result<(), ()> {
    expect_error_hints(
        "tests/should_err/type_spec_hint.er",
        vec![
            Some("Do you mean `{1, 2}`?"),
            Some("Do you mean `{1, 2}`?"),
            Some("Do you mean `[Int; 2]`?"),
            Some("Do you mean `(Int, Str)`?"),
            Some("Do you mean `{x = Int}`?"),
            Some("Do you mean `{x = Int!}`?"),
            Some("Do you mean `{I: Int! | I > 0}`?"),
            Some("Do you mean `{1}`?"),
            Some("Do you mean `NoneType`?"),
        ],
    )
}

#[test]
fn exec_chained_comparison_err() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/chained_comparison.er", 0, 3)
}

#[test]
fn exec_unfoldable_const_err() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/unfoldable_const.er", 7, 8)
}

#[test]
fn exec_stateful_const_err() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/stateful_const.er", 9, 7)
}

#[test]
fn exec_set() -> Result<(), ()> {
    expect_compile_failure("examples/set.er", 3, 1)
}

#[test]
fn exec_set_type_err() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/set_type.er", 0, 3)
}

#[test]
fn exec_side_effect() -> Result<(), ()> {
    expect_compile_failure("examples/side_effect.er", 5, 4)
}

#[test]
fn exec_side_effect_test() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/side_effect.er", 7, 6)
}

#[test]
fn exec_structural_err() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/structural.er", 1, 11)
}

#[test]
fn exec_structural_ambiguity_err() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/structural_ambiguity.er", 2, 2)
}

#[test]
fn exec_structural_trait_err() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/structural_trait.er", 0, 5)
}

#[test]
fn exec_structural_subtyping_err() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/structural_subtyping.er", 0, 3)
}

#[test]
fn exec_subtyping_err() -> Result<(), ()> {
    // NOTE: The content of some errors is semantically redundant and can be reduced.
    expect_compile_failure("tests/should_err/subtyping.er", 3, 15)
}

#[test]
fn exec_tuple_err() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/tuple.er", 0, 2)
}

#[test]
fn exec_list_add_err() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/list_add.er", 0, 4)
}

#[test]
fn exec_list_in_list_err() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/list_in_list.er", 0, 2)
}

#[test]
fn exec_tuple_ord_err() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/tuple_ord.er", 1, 9)?;
    let cannot = "elements of the tuples cannot be compared:";
    expect_error_msgs(
        "tests/should_err/tuple_ord.er",
        vec![
            (0, &format!("the 2nd {cannot} Nat and Str")),
            (1, &format!("the 2nd {cannot} NoneType and NoneType")),
            (
                2,
                &format!("the 1st {cannot} Tuple([Nat, Nat]) and Tuple([Nat, Str])"),
            ),
            (4, &format!("the 2nd {cannot} Nat and Str")),
            (6, &format!("the 2nd {cannot} Int or Str and Int or Str")),
        ],
    )
}

#[test]
fn exec_trait_err() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/trait.er", 2, 1)
}

#[test]
fn exec_try_op_err() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/try_op.er", 4, 4)
}

#[test]
fn exec_unwrap_err() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/unwrap.er", 5, 5)
}

#[test]
fn exec_callable() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/callable.er", 0, 5)
}

#[test]
fn exec_method_err() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/method.er", 0, 4)
}

#[test]
fn exec_move_err() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/move.er", 1, 4)
}

#[test]
fn exec_multiline_invalid_next() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/multi_line_invalid_nest.er", 0, 1)
}

#[test]
fn exec_none_err() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/none.er", 0, 1)
}

#[test]
fn exec_mut_err() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/mut.er", 0, 1)
}

#[test]
fn exec_narrowing_err() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/narrowing.er", 2, 2)
}

#[test]
fn exec_mut_type_err() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/mut_type.er", 1, 3)
}

#[test]
fn exec_mut_class_err() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/mut_class.er", 0, 4)
}

#[test]
fn exec_cycle_ref_err() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/cycle_ref.er", 0, 3)
}

#[test]
fn exec_mut_list_err() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/mut_list.er", 0, 7)
}

#[test]
fn exec_mut_dict_insert_err() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/mut_dict_insert.er", 0, 6)
}

#[test]
fn exec_max_min_err() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/max_min.er", 0, 8)
}

#[test]
fn exec_overload_err() -> Result<(), ()> {
    expect_error_hints(
        "tests/should_err/overload.er",
        vec![None, None, Some("Do you mean `default`?"), None, None],
    )
}

#[test]
fn exec_overload_err_msg() -> Result<(), ()> {
    const ITERABLE: &str =
        "|O <: Ord|(iterable: Iterable(O), *, default := O, key := (O) -> Ord) -> O";
    const ARGS: &str = "|O <: Ord|(arg1: O, arg2: O, *args: O, key := (O) -> Ord) -> O";
    let too_many = format!(
        "no overload of max accepts these arguments
* {ITERABLE}
    max takes 1 positional argument, but 2 were passed
* {ARGS}
    the type of max::arg1 (the 1st argument) is mismatched: expected: Ord, but found: List({{1}}, 1) (the value [1])"
    );
    let missing = format!(
        "no overload of max accepts these arguments
* {ITERABLE}
    the type of max::iterable (the 1st argument) is mismatched: expected: Iterable(Ord), but found: Nat (the value 1)
* {ARGS}
    missing 1 argument for max: arg2 (2nd param)"
    );
    let keyword = format!(
        "no overload of max accepts these arguments
* {ITERABLE}
    max got unexpected keyword argument defalt
* {ARGS}
    missing 1 argument for max: arg2 (2nd param)"
    );
    expect_error_location_and_msg(
        "tests/should_err/overload.er",
        vec![
            // the candidates disagree: the callee
            (Location::range(1, 8, 1, 11), Some(&too_many)),
            // the argument
            (Location::range(2, 12, 2, 13), Some(&missing)),
            (Location::range(3, 17, 3, 23), Some(&keyword)),
            (Location::range(4, 15, 4, 18), None),
            (Location::range(5, 8, 5, 11), None),
        ],
    )
}

#[test]
fn exec_mut_dict_err() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/mut_dict.er", 1, 5)
}

#[test]
fn exec_quantified_err() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/quantified.er", 0, 3)
}

#[test]
fn exec_type_app_err() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/type_app.er", 5, 7)
}

#[test]
fn exec_reassign_err() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/reassign.er", 4, 4)
}

#[test]
fn exec_recursive_fn_err() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/recursive_fn.er", 0, 2)
}

#[test]
fn exec_refinement_err() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/refinement.er", 0, 19)
}

#[test]
fn exec_refinement_class_err() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/refinement_class.er", 0, 2)
}

#[test]
fn exec_use_itertools_err() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/use_itertools.er", 0, 1)
}

#[test]
fn exec_use_unit_err() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/use_unit.er", 0, 4)
}

#[test]
fn exec_var_args_err() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/var_args.er", 0, 4)
}

#[test]
fn exec_var_kwargs_err() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/var_kwargs.er", 0, 2)
}

#[test]
fn exec_visibility() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/visibility.er", 2, 7)
}

#[test]
fn exec_err_loc() -> Result<(), ()> {
    expect_error_location_and_msg(
        "tests/should_err/err_loc.er",
        vec![
            (Location::range(2, 11, 2, 16), None),
            (Location::range(7, 11, 7, 12), None),
            (
                Location::range(13, 21, 13, 27),
                Some("Int object has no attribute method"),
            ),
            (Location::range(10, 11, 10, 16), None),
        ],
    )
}

#[test]
fn test_semver() -> Result<(), ()> {
    expect_success("crates/erg_compiler/lib/std/semver.er", 0)
}

#[test]
fn exec_comment_indent() -> Result<(), ()> {
    expect_success("tests/should_ok/comment_indent.er", 0)
}

#[test]
fn exec_interp_brace() -> Result<(), ()> {
    expect_success("tests/should_ok/interp_brace.er", 0)
}

#[test]
fn exec_tuple_index_expr() -> Result<(), ()> {
    expect_success("tests/should_ok/tuple_index_expr.er", 0)
}

#[test]
fn exec_rest_var_pattern() -> Result<(), ()> {
    expect_success("tests/should_ok/rest_var_pattern.er", 0)
}

#[test]
fn exec_comprehension_discard() -> Result<(), ()> {
    expect_success("tests/should_ok/comprehension_discard.er", 0)
}

#[test]
fn exec_multiline_record() -> Result<(), ()> {
    expect_success("tests/should_ok/multiline_record.er", 0)
}

#[test]
fn exec_mut_reflected_ops() -> Result<(), ()> {
    expect_success("tests/should_ok/mut_reflected_ops.er", 0)
}

#[test]
fn exec_range_len() -> Result<(), ()> {
    expect_success("tests/should_ok/range_len.er", 0)
}

#[test]
fn exec_strict_map() -> Result<(), ()> {
    expect_success("tests/should_ok/strict_map.er", 0)
}

#[test]
fn exec_early_exit() -> Result<(), ()> {
    expect_success("tests/should_ok/early_exit.er", 2)
}

#[test]
fn exec_untyped_local_pyimport() -> Result<(), ()> {
    expect_success("tests/should_ok/untyped_local_pyimport.er", 0)
}

#[test]
fn exec_pyi_stub_fallback() -> Result<(), ()> {
    expect_success("tests/should_ok/pyi_stub_fallback.er", 0)
}

#[test]
fn exec_try_handlers() -> Result<(), ()> {
    expect_success("tests/should_ok/try_handlers.er", 0)
}

#[test]
fn exec_pystd_arithmetic() -> Result<(), ()> {
    expect_success("tests/should_ok/pystd_arithmetic.er", 0)
}

#[test]
fn exec_pystd_signatures() -> Result<(), ()> {
    expect_success("tests/should_ok/pystd_signatures.er", 0)
}

#[test]
fn exec_loop_narrowing_many_uses() -> Result<(), ()> {
    expect_success("tests/should_ok/loop_narrowing_many_uses.er", 0)
}

#[test]
fn exec_unannotated_param() -> Result<(), ()> {
    expect_success("tests/should_ok/unannotated_param.er", 0)
}

#[test]
fn exec_unannotated_param_err() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/unannotated_param.er", 3, 2)
}

#[test]
fn exec_recursive_sum() -> Result<(), ()> {
    expect_success("tests/should_ok/recursive_sum.er", 0)
}

#[test]
fn exec_recursive_sum_err() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/recursive_sum.er", 2, 4)
}

#[test]
fn exec_float_cast() -> Result<(), ()> {
    expect_success("tests/should_ok/float_cast.er", 0)
}

#[test]
fn exec_float_mix_err() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/float_mix.er", 0, 15)
}

#[test]
fn exec_cmp_narrowing() -> Result<(), ()> {
    expect_success("tests/should_ok/cmp_narrowing.er", 0)
}

#[test]
fn exec_cmp_narrowing_err() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/cmp_narrowing.er", 3, 5)
}

#[test]
fn exec_pystd_classes() -> Result<(), ()> {
    expect_success("tests/should_ok/pystd_classes.er", 0)
}

#[test]
fn exec_pystd_classes_err() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/pystd_classes.er", 0, 5)
}

#[test]
fn exec_const_pattern() -> Result<(), ()> {
    expect_success("tests/should_ok/const_pattern.er", 0)
}

#[test]
fn exec_const_pattern_err() -> Result<(), ()> {
    expect_compile_failure("tests/should_err/const_pattern.er", 4, 4)
}

#[test]
fn exec_pystd_runtime() -> Result<(), ()> {
    expect_success("tests/should_ok/pystd_runtime.er", 0)
}

#[test]
fn exec_builtin_signatures() -> Result<(), ()> {
    expect_success("tests/should_ok/builtin_signatures.er", 0)
}
