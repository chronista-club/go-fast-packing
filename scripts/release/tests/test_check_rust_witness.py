from __future__ import annotations

import importlib.util
import unittest
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parents[3]
SPEC = importlib.util.spec_from_file_location(
    "check_rust_witness", REPO_ROOT / "formal" / "check_rust_witness.py"
)
assert SPEC and SPEC.loader
WITNESS = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(WITNESS)

VALID_TRAIT_HTML = (
    '<!DOCTYPE html><html><body>'
    '<h2 id="implementors">Implementors</h2>'
    '<div id="implementors-list"></div>'
    '<script src="../../trait.impl/gfp_estimate_core/update/trait.ExclusiveLockGuard.js"></script>'
    '</body></html>'
)

VALID_IMPL_ENTRY = (
    'impl <a class="trait" href="gfp_estimate_core/update/trait.ExclusiveLockGuard.html" '
    'title="trait gfp_estimate_core::update::ExclusiveLockGuard">ExclusiveLockGuard</a> for '
    '<a class="struct" href="gfp_case_store/store/struct.ExclusiveCaseLock.html" '
    'title="struct gfp_case_store::store::ExclusiveCaseLock">ExclusiveCaseLock</a>'
)


def make_trait_js(entries: list[list[object]]) -> str:
    import json

    return (
        "(function() {\n"
        f"    const implementors = Object.fromEntries({json.dumps(entries)});\n"
        "    if (window.register_implementors) { window.register_implementors(implementors); }\n"
        "})()\n"
    )


class CheckRustWitnessTests(unittest.TestCase):
    def test_accepts_sole_canonical_exclusive_case_lock_impl(self) -> None:
        self.assertEqual(WITNESS.verify_trait_html(VALID_TRAIT_HTML), [])
        js_linked = make_trait_js([["gfp_case_store", [[VALID_IMPL_ENTRY, 0]]]])
        self.assertEqual(WITNESS.verify_lib_implementors(js_linked), [])
        # `cargo doc --workspace` 並列実行時は定義元クレート完了前に下流 rustdoc が走るため trait 側リンクが省略される場合がある
        unlinked_trait_entry = (
            "impl ExclusiveLockGuard for "
            '<a class="struct" href="gfp_case_store/store/struct.ExclusiveCaseLock.html" '
            'title="struct gfp_case_store::store::ExclusiveCaseLock">ExclusiveCaseLock</a>'
        )
        js_parallel = make_trait_js([["gfp_case_store", [[unlinked_trait_entry, 0]]]])
        self.assertEqual(WITNESS.verify_lib_implementors(js_parallel), [])
        self.assertEqual(WITNESS.verify_bin_implementors(None), [])
        self.assertEqual(WITNESS.verify_bin_implementors(make_trait_js([])), [])

    def test_rejects_same_crate_impl_in_gfp_estimate_core_html(self) -> None:
        rogue_html = VALID_TRAIT_HTML.replace(
            '<div id="implementors-list"></div>',
            '<div id="implementors-list"><section id="impl-ExclusiveLockGuard-for-LocalRogue"></section></div>',
        )
        errors = WITNESS.verify_trait_html(rogue_html)
        self.assertTrue(any("同一クレート実装" in e for e in errors), errors)

    def test_rejects_aliased_or_foreign_crate_impl_resolved_by_rustdoc(self) -> None:
        # `use gfp_estimate_core::update::ExclusiveLockGuard as Alias; impl Alias for Fake`
        # は rustdoc の型解決後に常に正規名 `trait gfp_estimate_core::update::ExclusiveLockGuard` として出力される。
        aliased_entry = (
            'impl <a class="trait" href="gfp_estimate_core/update/trait.ExclusiveLockGuard.html" '
            'title="trait gfp_estimate_core::update::ExclusiveLockGuard">ExclusiveLockGuard</a> for '
            '<a class="struct" href="gfp_estimate/struct.Fake.html" '
            'title="struct gfp_estimate::Fake">Fake</a>'
        )
        js = make_trait_js(
            [
                ["gfp_case_store", [[VALID_IMPL_ENTRY, 0]]],
                ["gfp_estimate", [[aliased_entry, 0]]],
            ]
        )
        errors = WITNESS.verify_lib_implementors(js)
        self.assertTrue(any("許可外クレート `gfp_estimate`" in e for e in errors), errors)

    def test_rejects_reference_wrapper_or_shadowed_struct_in_gfp_case_store(self) -> None:
        ref_entry = VALID_IMPL_ENTRY.replace("for <a", "for &amp;<a")
        ref_errors = WITNESS.verify_lib_implementors(
            make_trait_js([["gfp_case_store", [[ref_entry, 0]]]])
        )
        self.assertTrue(any("実装シグネチャが不正" in e for e in ref_errors), ref_errors)

        shadow_entry = VALID_IMPL_ENTRY.replace(
            "struct gfp_case_store::store::ExclusiveCaseLock",
            "struct gfp_case_store::other::ExclusiveCaseLock",
        )
        shadow_errors = WITNESS.verify_lib_implementors(
            make_trait_js([["gfp_case_store", [[shadow_entry, 0]]]])
        )
        self.assertTrue(any("実装対象パスが" in e for e in shadow_errors), shadow_errors)

        empty_errors = WITNESS.verify_lib_implementors(make_trait_js([]))
        self.assertTrue(any("実装数が不正" in e for e in empty_errors), empty_errors)

    def test_rejects_any_binary_target_impl(self) -> None:
        bin_rogue = (
            'impl <a class="trait" href="gfp_estimate_core/update/trait.ExclusiveLockGuard.html" '
            'title="trait gfp_estimate_core::update::ExclusiveLockGuard">ExclusiveLockGuard</a> for '
            '(<a class="struct" href="gfp_app/struct.BinRogue.html" '
            'title="struct gfp_app::BinRogue">BinRogue</a>,)'
        )
        errors = WITNESS.verify_bin_implementors(
            make_trait_js([["gfp_app", [[bin_rogue, 0]]]])
        )
        self.assertTrue(any("バイナリターゲット `gfp_app`" in e for e in errors), errors)


if __name__ == "__main__":
    unittest.main()
