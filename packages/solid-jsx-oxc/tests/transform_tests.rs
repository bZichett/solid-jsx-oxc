//! Comprehensive transform tests
//!
//! These tests verify the OXC compiler output matches expected SolidJS patterns.

use common::GenerateMode;
use solid_jsx_oxc::{transform, TransformOptions};

/// Helper to normalize whitespace for comparison
fn normalize(s: &str) -> String {
    s.lines()
        .map(|l| l.trim())
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

/// Test helper that transforms and returns normalized code
fn transform_dom(source: &str) -> String {
    let result = transform(source, None).expect("the source parses");
    normalize(&result.code)
}

fn transform_ssr(source: &str) -> String {
    let options = TransformOptions {
        generate: GenerateMode::Ssr,
        ..TransformOptions::solid_defaults()
    };
    let result = transform(source, Some(options)).expect("the source parses");
    normalize(&result.code)
}

// ============================================================================
// DOM: Basic Elements
// ============================================================================

#[test]
fn test_dom_static_element() {
    let code = transform_dom(r#"<div class="hello">world</div>"#);
    assert!(code.contains("template(`<div class=\"hello\">world</div>`)"));
    assert!(code.contains("cloneNode(true)"));
}

#[test]
fn test_dom_nested_elements() {
    let code = transform_dom(r#"<div><span>hello</span><p>world</p></div>"#);
    assert!(code.contains("template(`<div><span>hello</span><p>world</p></div>`)"));
}

#[test]
fn test_dom_void_element() {
    let code = transform_dom(r#"<input type="text" />"#);
    assert!(code.contains("template(`<input type=\"text\">`)"));
    // Void elements don't have closing tags
    assert!(!code.contains("</input>"));
}

#[test]
fn test_dom_self_closing() {
    let code = transform_dom(r#"<div />"#);
    assert!(code.contains("template(`<div></div>`)"));
}

// ============================================================================
// DOM: Dynamic Attributes
// ============================================================================

#[test]
fn test_dom_dynamic_class() {
    let code = transform_dom(r#"<div class={style()}>content</div>"#);
    assert!(code.contains("effect"));
    assert!(code.contains("setAttribute"));
    assert!(code.contains("style()"));
}

#[test]
fn test_dom_dynamic_attr_uses_helper_not_dom_method() {
    // Dynamic attributes must go through the dom-expressions helper
    // `setAttribute(el, name, value)` which REMOVES the attribute when the
    // value is null/undefined. The raw DOM method `el.setAttribute(...)`
    // coerces undefined to the string "undefined" (e.g. aria-label="undefined").
    let code = transform_dom(r#"<button aria-label={cond() ? "x" : undefined}>go</button>"#);
    assert!(
        code.contains(r#"setAttribute(_el$1, "aria-label""#)
            || code.contains(r#"setAttribute(_el$, "aria-label""#),
        "expected helper call setAttribute(el, name, value):\n{code}"
    );
    assert!(
        !code.contains(".setAttribute("),
        "must not call the raw DOM method:\n{code}"
    );
}

#[test]
fn test_dom_dynamic_multiple_attrs() {
    let code = transform_dom(r#"<div class={cls()} id={id()}>content</div>"#);
    assert!(code.contains("cls()"));
    assert!(code.contains("id()"));
}

#[test]
fn test_dom_mixed_static_dynamic() {
    let code = transform_dom(r#"<div class="static" id={dynamic()}>content</div>"#);
    // Static class should be in template
    assert!(code.contains("class=\"static\""));
    // Dynamic id should use effect
    assert!(code.contains("dynamic()"));
}

#[test]
fn test_dom_boolean_attribute() {
    let code = transform_dom(r#"<input disabled />"#);
    assert!(code.contains("disabled"));
}

#[test]
fn test_dom_class_namespace_binding() {
    let code = transform_dom(r#"<div class:my-class={props.active} />"#);
    assert!(code.contains("classList.toggle"));
    assert!(code.contains("\"my-class\""));
    assert!(code.contains("props.active"));
}

#[test]
fn test_dom_style_namespace_binding() {
    let code = transform_dom(r#"<div style:padding-top={props.top} />"#);
    assert!(code.contains("setStyleProperty"));
    assert!(code.contains("\"padding-top\""));
    assert!(code.contains("props.top"));
}

#[test]
fn test_dom_dynamic_attribute_guards_on_previous_value() {
    // A dynamic attribute must only be written when its value actually CHANGED.
    // Re-writing an identical value is not a no-op on several DOM targets:
    // `<video>`/`<audio>` src restarts media resource selection (currentTime to
    // 0, paused), `<iframe>` src reloads the frame, `<img>` src re-enters the
    // image loading algorithm. Regression: without the guard, every ProseMirror
    // update() re-set an unchanged `src` and playback restarted about a second
    // in — the element survived, its playback did not.
    let code = transform_dom(r#"<video src={s()} />"#);
    assert!(
        code.contains("_p$ =>") || code.contains("(_p$) =>"),
        "dynamic attr effect must take the previous value as a param:\n{code}"
    );
    assert!(
        code.contains("const _v$ = s()"),
        "the source expression must be read ONCE into _v$, not evaluated twice:\n{code}"
    );
    assert!(
        code.contains("_v$ !== _p$"),
        "the write must be guarded on _v$ !== _p$:\n{code}"
    );
    assert!(
        code.contains("return _v$"),
        "the effect must return _v$ so prev tracks the latest value:\n{code}"
    );
    // The write itself still goes through the dom-expressions helper, and now
    // targets the hoisted _v$ rather than re-invoking the accessor.
    assert!(
        code.contains(r#"setAttribute(_el$1, "src", _v$)"#)
            || code.contains(r#"setAttribute(_el$, "src", _v$)"#),
        "the guarded write must pass _v$ to setAttribute:\n{code}"
    );
    assert!(
        !code.contains(r#"setAttribute(_el$1, "src", s())"#),
        "the accessor must not be re-invoked inside the write:\n{code}"
    );
}

#[test]
fn test_dom_property_assignment_guards_on_previous_value() {
    // Same guard for the property path (PROPERTIES / className), not just the
    // setAttribute path — an unguarded property write is the same wasted write,
    // and for some properties the same observable reset.
    let code = transform_dom(r#"<video controls={c()} />"#);
    assert!(
        code.contains("const _v$ = c()"),
        "property binding must hoist its value:\n{code}"
    );
    assert!(
        code.contains("_v$ !== _p$"),
        "property write must be guarded:\n{code}"
    );
}

#[test]
fn test_dom_class_list_object_threads_prev() {
    // The classList object form must thread the previous value (_p$) into the
    // diffing helper so it can REMOVE keys that flip false, not just add the
    // truthy ones. Regression: without prev, `classList(el, value)` left two
    // items highlighted because the old `--active` class was never cleared.
    let code = transform_dom(r#"<div classList={{ active: props.value === x }} />"#);
    assert!(code.contains("classList"), "expected classList helper:\n{code}");
    // Effect arrow must take a prev param AND pass it as the helper's 3rd arg.
    assert!(
        code.contains("_p$ =>") || code.contains("(_p$) =>"),
        "classList effect must be a one-param arrow (_p$ => …):\n{code}"
    );
    assert!(
        code.contains(", _p$)"),
        "classList(...) must receive _p$ as its prev (3rd) argument:\n{code}"
    );
}

#[test]
fn test_dom_style_object_threads_prev() {
    // Same prev-threading requirement for the object `style` diffing helper.
    let code = transform_dom(r#"<div style={{ color: c() }} />"#);
    assert!(code.contains("style"), "expected style helper:\n{code}");
    assert!(
        code.contains(", _p$)"),
        "style(...) must receive _p$ as its prev (3rd) argument:\n{code}"
    );
}

// ============================================================================
// DOM: JSX text whitespace
// ============================================================================

#[test]
fn test_dom_text_keeps_same_line_space_after_element() {
    // A same-line space between an inline element and trailing text is
    // significant per JSX rules — only whitespace runs containing a newline
    // collapse away. Regression: `<code>plan</code> — tour` rendered as
    // `plan— tour` because the trailing newline made trim strip the leading
    // space of the first line too.
    let code = transform_dom("<h1>\n  <code>plan</code> — tour\n</h1>");
    assert!(
        code.contains("</code> — tour"),
        "space after </code> must survive:\n{code}"
    );
}

#[test]
fn test_dom_text_keeps_same_line_space_after_expression() {
    // `{n} skipped` followed by a newline must keep the space before "skipped".
    let code = transform_dom("<span>\n  {a} commands · {b} skipped\n  {c}\n</span>");
    assert!(
        code.contains(" skipped"),
        "space between expression and text must survive:\n{code}"
    );
}

#[test]
fn test_dom_text_multiline_indentation_still_collapses() {
    // Pure indentation/newline runs still collapse to a single joining space.
    let code = transform_dom("<p>\n  hello\n  world\n</p>");
    assert!(
        code.contains("hello world"),
        "multi-line text should join with single spaces:\n{code}"
    );
}

// ============================================================================
// DOM: Event Handlers
// ============================================================================

#[test]
fn test_dom_onclick_delegated() {
    let code = transform_dom(r#"<button onClick={handler}>click</button>"#);
    // Delegated events use $$eventName
    assert!(code.contains("$$click"));
    assert!(code.contains("delegateEvents"));
}

#[test]
fn test_dom_oncapture_not_delegated() {
    let code = transform_dom(r#"<button onClickCapture={handler}>click</button>"#);
    // Capture events are not delegated
    assert!(code.contains("addEventListener"));
}

#[test]
fn test_dom_onscroll_not_delegated() {
    let code = transform_dom(r#"<div onScroll={handler}>scroll</div>"#);
    // scroll is not delegated by default
    assert!(code.contains("addEventListener") || code.contains("onscroll"));
}

#[test]
fn test_dom_compound_event_name_lowercase() {
    // Compound event names like onMouseDown should become "mousedown" (all lowercase)
    let code = transform_dom(r#"<div onMouseDown={handler}>test</div>"#);
    assert!(
        code.contains("$$mousedown"),
        "onMouseDown should produce lowercase 'mousedown', got: {}",
        code
    );
}

// ============================================================================
// DOM: Dynamic Children
// ============================================================================

#[test]
fn test_dom_dynamic_text_child() {
    let code = transform_dom(r#"<div>{count()}</div>"#);
    assert!(code.contains("insert"));
    assert!(code.contains("count()"));
}

#[test]
fn test_dom_multiple_dynamic_children() {
    let code = transform_dom(r#"<div>{a()}{b()}</div>"#);
    assert!(code.contains("a()"));
    assert!(code.contains("b()"));
}

#[test]
fn test_dom_mixed_children() {
    let code = transform_dom(r#"<div>Hello {name()}!</div>"#);
    // Static text in template, dynamic inserted
    assert!(code.contains("insert"));
    assert!(code.contains("name()"));
}

#[test]
fn test_dom_mixed_text_inserts_before_marker() {
    let code = transform_dom(r#"<div>Hello {name()}!</div>"#);
    // Whitespace is preserved: "Hello " keeps trailing space
    assert!(
        code.contains("<div>Hello <!>!</div>"),
        "Template should preserve space before marker, got: {}",
        code
    );
    assert!(
        code.contains("insert(_el$1, () => name(), _el$2)"),
        "Should insert with marker, got: {}",
        code
    );
}

#[test]
fn test_dom_nested_element_after_text_walks_next_sibling() {
    let code = transform_dom(r#"<div>Hello <span class={style()}>world</span></div>"#);
    assert!(code.contains("firstChild.nextSibling"));
    assert!(code.contains("style()"));
}

#[test]
fn test_dom_component_between_elements_inserts_before_marker() {
    let code = transform_dom(r#"<div><span>text</span><Counter /><p>more</p></div>"#);
    assert!(code.contains("<span>text</span><!><p>more</p>"));
    assert!(code.contains("insert(_el$1, createComponent(Counter, {}), _el$2)"));
}

// ============================================================================
// DOM: Refs
// ============================================================================

#[test]
fn test_dom_ref_variable() {
    let code = transform_dom(r#"<div ref={myRef}>content</div>"#);
    assert!(code.contains("myRef"));
}

#[test]
fn test_dom_ref_callback() {
    let code = transform_dom(r#"<div ref={el => setRef(el)}>content</div>"#);
    assert!(code.contains("setRef"));
}

#[test]
fn test_dom_ref_const_identifier_no_assignment_fallback() {
    let code = transform_dom(
        r#"
        const [header, setHeader] = createSignal();
        <div ref={setHeader}>content</div>
        "#,
    );
    assert!(code.contains("setHeader"), "Output was:\n{code}");
    assert!(!code.contains("setHeader=_el$"), "Output was:\n{code}");
}

#[test]
fn test_component_ref_const_identifier_passed_directly() {
    // Component refs for const bindings (signal setters) should be passed directly
    // without the typeof ternary wrapper, matching babel-plugin-jsx-dom-expressions.
    let code = transform_dom(
        r#"
        const [ref, setRef] = createSignal();
        const Child = (p) => p;
        <Child ref={setRef}>content</Child>
        "#,
    );
    eprintln!("=== Component ref const output ===\n{code}\n===");
    assert!(code.contains("ref: setRef"), "Expected direct ref pass, output was:\n{code}");
    assert!(!code.contains("typeof"), "Should not have typeof check for const ref, output was:\n{code}");
}

#[test]
fn test_component_ref_signal_setter_realistic() {
    // Realistic pattern from agents-sidebar.tsx
    let code = transform_dom(
        r#"
        import { createSignal } from "solid-js";
        const [searchInputRef, setSearchInputRef] = createSignal(null);
        const Input = (p) => p;
        <Input ref={setSearchInputRef} placeholder="Search" />
        "#,
    );
    eprintln!("=== Realistic component ref output ===\n{code}\n===");
    assert!(!code.contains("typeof"), "Should not have typeof check for const signal setter ref, output was:\n{code}");
    assert!(!code.contains("setSearchInputRef ="), "Should not assign to const, output was:\n{code}");
}

#[test]
fn test_component_ref_let_variable_gets_ternary() {
    // Component refs for let variables should still get the typeof ternary.
    let code = transform_dom(
        r#"
        let childRef;
        const Child = (p) => p;
        <Child ref={childRef}>content</Child>
        "#,
    );
    assert!(code.contains("typeof"), "Expected typeof check for let ref, output was:\n{code}");
}

#[test]
fn test_component_ref_arrow_function_passed_directly() {
    // Arrow function refs should be passed directly.
    let code = transform_dom(
        r#"
        let el;
        const Child = (p) => p;
        <Child ref={e => el = e}>content</Child>
        "#,
    );
    assert!(!code.contains("typeof"), "Should not have typeof check for arrow function ref, output was:\n{code}");
}

#[test]
fn test_dom_does_not_duplicate_existing_solid_web_imports() {
    let code = transform_dom(
        r#"
        import { mergeProps } from "solid-js/web";
        const props = {};
        const Comp = (p) => p;
        <Comp {...props} a={1} />
        "#,
    );
    assert!(code.contains("solid-js/web"), "Output was:\n{code}");
    assert_eq!(code.matches("solid-js/web").count(), 1, "Output was:\n{code}");
}

#[test]
fn test_dom_does_not_duplicate_mergeprops_from_solid_js() {
    // mergeProps can be imported from "solid-js" (re-export) instead of "solid-js/web"
    // The transformer should not add a duplicate import
    let code = transform_dom(
        r#"
        import { mergeProps } from "solid-js";
        const props = {};
        const Comp = (p) => p;
        <Comp {...props} a={1} />
        "#,
    );
    // Should use the existing mergeProps import, not add a new one
    assert!(
        !code.contains("mergeProps } from \"solid-js/web\""),
        "Should not add duplicate mergeProps import from solid-js/web. Output was:\n{code}"
    );
    // The existing import should be preserved
    assert!(
        code.contains("mergeProps } from \"solid-js\""),
        "Should preserve the existing mergeProps import from solid-js. Output was:\n{code}"
    );
}

#[test]
fn test_dom_namespace_import_from_solid_web_adds_separate_helper_import() {
    let code = transform_dom(
        r#"
        import * as Solid from "solid-js/web";
        <div>{count()}</div>
        "#,
    );

    assert!(
        !code.contains("* as Solid, {") && !code.contains("* as Solid , {"),
        "Should not merge named helpers into namespace import. Output was:\n{code}"
    );
    assert_eq!(
        code.matches("solid-js/web").count(),
        2,
        "Expected namespace import + separate helper import. Output was:\n{code}"
    );
}

// ============================================================================
// DOM: Style
// ============================================================================

#[test]
fn test_dom_style_string() {
    let code = transform_dom(r#"<div style="color: red">content</div>"#);
    assert!(code.contains("style=\"color: red\""));
}

#[test]
fn test_dom_style_object_static() {
    let code = transform_dom(r#"<div style={{ color: 'red', fontSize: 14 }}>content</div>"#);
    // Should be inlined as static style
    assert!(code.contains("color: red"));
    assert!(code.contains("font-size: 14px"));
}

#[test]
fn test_dom_style_object_dynamic() {
    let code = transform_dom(r#"<div style={styles()}>content</div>"#);
    assert!(code.contains("style("));
    assert!(code.contains("styles()"));
}

// ============================================================================
// DOM: innerHTML/textContent
// ============================================================================

#[test]
fn test_dom_innerhtml() {
    let code = transform_dom(r#"<div innerHTML={html} />"#);
    assert!(code.contains(".innerHTML"));
    assert!(code.contains("html"));
}

#[test]
fn test_dom_textcontent() {
    let code = transform_dom(r#"<div textContent={text} />"#);
    assert!(code.contains(".textContent"));
    assert!(code.contains("text"));
}

// ============================================================================
// DOM: Spread
// ============================================================================

#[test]
fn test_dom_spread() {
    let code = transform_dom(r#"<div {...props}>content</div>"#);
    assert!(code.contains("spread"));
    assert!(code.contains("props"));
}

// ============================================================================
// DOM: Nested Dynamic Elements
// ============================================================================

#[test]
fn test_dom_nested_dynamic_element() {
    let code = transform_dom(r#"<div><span class={style()}>nested</span></div>"#);
    // Should walk to nested element
    assert!(code.contains("firstChild"));
    assert!(code.contains("style()"));
}

#[test]
fn test_dom_deeply_nested() {
    let code = transform_dom(r#"<div><span><a href={url()}>link</a></span></div>"#);
    // Should walk: firstChild.firstChild
    assert!(code.contains("firstChild"));
    assert!(code.contains("url()"));
}

// ============================================================================
// DOM: Components
// ============================================================================

#[test]
fn test_dom_component_basic() {
    let code = transform_dom(r#"<Button />"#);
    assert!(code.contains("createComponent"));
    assert!(code.contains("Button"));
}

#[test]
fn test_dom_component_with_props() {
    let code = transform_dom(r#"<Button onClick={handler} label="Click" />"#);
    assert!(code.contains("createComponent"));
    assert!(code.contains("onClick"));
    assert!(code.contains("handler"));
    assert!(code.contains("label"));
}

#[test]
fn test_dom_component_with_children() {
    let code = transform_dom(r#"<Button>Click me</Button>"#);
    assert!(code.contains("createComponent"));
    assert!(code.contains("children"));
    assert!(code.contains("Click me"));
}

#[test]
fn test_dom_component_with_jsx_children() {
    let code = transform_dom(r#"<Button><span>icon</span> Click</Button>"#);
    assert!(code.contains("createComponent"));
    // Children should include the span template
    assert!(code.contains("template"));
}

#[test]
fn test_dom_component_nested_in_element() {
    // This is the critical test - components inside native elements
    // should be transformed with insert() + createComponent()
    let code = transform_dom(r#"<main><Counter /></main>"#);

    // Should have a template for the parent element with a placeholder marker
    assert!(
        code.contains("template"),
        "Should create template for parent element"
    );
    assert!(
        code.contains("<main>"),
        "Template should contain main element"
    );

    // The component should be transformed with createComponent
    assert!(
        code.contains("createComponent"),
        "Should use createComponent for Counter"
    );
    assert!(
        code.contains("Counter"),
        "Should reference Counter component"
    );

    // Should use insert() to place the component in the DOM
    assert!(
        code.contains("insert("),
        "Should use insert() for dynamic component child"
    );

    // Should NOT have <Counter> as literal HTML in the template
    assert!(
        !code.contains("<Counter>"),
        "Counter should NOT be literal HTML in template"
    );
}

#[test]
fn test_dom_multiple_components_nested_in_element() {
    let code = transform_dom(r#"<div><Header /><Content /><Footer /></div>"#);

    // Should create template with placeholder
    assert!(code.contains("template"));
    assert!(code.contains("<div>"));

    // All components should be transformed
    assert!(code.contains("createComponent"));

    // Should have multiple insert calls
    let insert_count = code.matches("insert(").count();
    assert!(
        insert_count >= 3,
        "Should have insert() for each component, found {}",
        insert_count
    );

    // Components should NOT be literal HTML
    assert!(!code.contains("<Header>"));
    assert!(!code.contains("<Content>"));
    assert!(!code.contains("<Footer>"));
}

#[test]
fn test_dom_mixed_elements_and_components() {
    let code = transform_dom(r#"<div><span>text</span><Counter /><p>more</p></div>"#);

    // Native elements should be in template
    assert!(code.contains("<span>text</span>"));
    assert!(code.contains("<p>more</p>"));

    // Component should use createComponent + insert
    assert!(code.contains("createComponent"));
    assert!(code.contains("Counter"));
    assert!(code.contains("insert("));

    // Counter should NOT be literal HTML
    assert!(!code.contains("<Counter>"));
}

#[test]
fn test_dom_deeply_nested_component() {
    // Component nested multiple levels deep
    let code = transform_dom(r#"<div><main><Counter /></main></div>"#);

    // Template should have placeholder in the nested element
    assert!(code.contains("<div><main><!></main></div>"));

    // Should walk to the parent element (main)
    assert!(
        code.contains("firstChild"),
        "Should walk to nested parent element"
    );

    // Should insert the component
    assert!(code.contains("createComponent"));
    assert!(code.contains("Counter"));
    assert!(code.contains("insert("));

    // Counter should NOT be literal HTML
    assert!(!code.contains("<Counter>"));
}

#[test]
fn test_dom_very_deeply_nested_component() {
    let code = transform_dom(r#"<div><section><article><MyComponent /></article></section></div>"#);

    // Template should have placeholder
    assert!(code.contains("<div><section><article><!></article></section></div>"));

    // Should walk through nested elements
    assert!(
        code.contains("firstChild.firstChild"),
        "Should walk through multiple levels"
    );

    // Should use createComponent + insert
    assert!(code.contains("createComponent"));
    assert!(code.contains("MyComponent"));
    assert!(code.contains("insert("));

    // Component should NOT be literal HTML
    assert!(!code.contains("<MyComponent>"));
}

// ============================================================================
// DOM: Built-in Components
// ============================================================================

#[test]
fn test_dom_for() {
    let code = transform_dom(r#"<For each={items}>{item => <div>{item}</div>}</For>"#);
    assert!(code.contains("createComponent"));
    assert!(code.contains("For"));
    assert!(code.contains("get each()"));
    assert!(code.contains("items"));
}

#[test]
fn test_dom_show() {
    let code = transform_dom(r#"<Show when={visible}><div>shown</div></Show>"#);
    assert!(code.contains("createComponent"));
    assert!(code.contains("Show"));
    assert!(code.contains("get when()"));
    assert!(code.contains("visible"));
    assert!(
        code.contains("cloneNode(true)"),
        "Show children should be transformed JSX output"
    );
}

#[test]
fn test_dom_show_with_fallback() {
    let code = transform_dom(
        r#"<Show when={visible} fallback={<div>hidden</div>}><div>shown</div></Show>"#,
    );
    assert!(code.contains("Show"));
    assert!(code.contains("get fallback()"));
    assert!(
        code.contains("cloneNode(true)"),
        "Show fallback/children JSX should be transformed"
    );
}

#[test]
fn test_dom_show_with_event_child() {
    let code =
        transform_dom(r#"<Show when={visible}><button onClick={handler}>ok</button></Show>"#);
    assert!(code.contains("Show"));
    assert!(
        code.contains("$$click"),
        "Event handler should compile to delegated $$click assignment"
    );
    assert!(
        code.contains("return _el$"),
        "Show child should return the created element (not just a side effect)"
    );
}

#[test]
fn test_dom_switch_match() {
    let code =
        transform_dom(r#"<Switch><Match when={a}>A</Match><Match when={b}>B</Match></Switch>"#);
    assert!(code.contains("Switch"));
    assert!(code.contains("Match"));
}

#[test]
fn test_dom_index() {
    let code = transform_dom(r#"<Index each={items}>{(item, i) => <div>{i()}</div>}</Index>"#);
    assert!(code.contains("Index"));
    assert!(code.contains("get each()"));
}

#[test]
fn test_dom_suspense() {
    let code =
        transform_dom(r#"<Suspense fallback={<div>Loading...</div>}><Content /></Suspense>"#);
    assert!(code.contains("Suspense"));
    assert!(code.contains("get fallback()"));
}

#[test]
fn test_dom_error_boundary() {
    let code = transform_dom(
        r#"<ErrorBoundary fallback={err => <div>{err}</div>}><Content /></ErrorBoundary>"#,
    );
    assert!(code.contains("ErrorBoundary"));
}

// ============================================================================
// SSR: Basic Elements
// ============================================================================

#[test]
fn test_ssr_static_element() {
    let code = transform_ssr(r#"<div class="hello">world</div>"#);
    // SSR should output string or ssr template
    assert!(code.contains("<div") && code.contains("</div>"));
}

#[test]
fn test_ssr_dynamic_attribute() {
    let code = transform_ssr(r#"<div class={style()}>content</div>"#);
    assert!(code.contains("ssr`"));
    assert!(code.contains("escape"));
    assert!(code.contains("style()"));
}

#[test]
fn test_ssr_dynamic_child() {
    let code = transform_ssr(r#"<div>{count()}</div>"#);
    assert!(code.contains("ssr`"));
    assert!(code.contains("escape"));
    assert!(code.contains("count()"));
}

#[test]
fn test_ssr_component() {
    let code = transform_ssr(r#"<Button onClick={handler}>Click</Button>"#);
    assert!(code.contains("createComponent"));
    assert!(code.contains("Button"));
}

#[test]
fn test_ssr_for() {
    let code = transform_ssr(r#"<For each={items}>{item => <li>{item}</li>}</For>"#);
    assert!(code.contains("For"));
    assert!(code.contains("get each()"));
}

#[test]
fn test_ssr_root_component_is_bare_create_component() {
    // A component at an expression root must NOT be wrapped in
    // ssr`${escape(...)}` — that stringifies its return value.
    let code = transform_ssr(r#"const el = <Button label="x" />;"#);
    assert!(code.contains("const el = createComponent(Button"));
    assert!(!code.contains("escape(createComponent"));
    assert!(!code.contains("ssr`"));
}

#[test]
fn test_ssr_component_child_of_component_stays_bare() {
    // Control-flow components (Switch/Match) rely on receiving the child
    // component's raw return value; ssr``/escape wrapping breaks branch
    // resolution and escapes the markup.
    let code = transform_ssr(
        r#"const el = <Switch fallback={<span>fb</span>}><Match when={true}><span>hit</span></Match></Switch>;"#,
    );
    assert!(code.contains("createComponent(Match"));
    assert!(!code.contains("escape(createComponent"));
    // Static element children/props become ssr(...) template objects, never
    // raw strings (raw strings get escaped as text by the runtime).
    assert!(code.contains(r#"ssr("<span>fb</span>")"#));
    assert!(code.contains(r#"ssr("<span>hit</span>")"#));
}

#[test]
fn test_ssr_static_element_child_of_component_is_template_object() {
    let code = transform_ssr(r#"const el = <Card><span>inner</span></Card>;"#);
    assert!(code.contains(r#"ssr("<span>inner</span>")"#));
    assert!(!code.contains(r#"children: "<span>"#));
}

#[test]
fn test_ssr_component_text_children_stay_raw() {
    // Runtime escapes component children on insertion; compile-time
    // escape_html here would double-escape.
    let code = transform_ssr(r#"const el = <Link>a & b</Link>;"#);
    assert!(code.contains(r#"children: "a & b""#));
    assert!(!code.contains("&amp;"));
}

#[test]
fn test_ssr_component_inside_element_is_escaped_in_template() {
    // Inside an element's ssr`` template the component interpolation keeps
    // its escape() wrapper (escape passes non-strings through at runtime).
    let code = transform_ssr(r#"const el = <div><Button /></div>;"#);
    assert!(code.contains("ssr`"));
    assert!(code.contains("escape(createComponent(Button"));
}

// ============================================================================
// Edge Cases
// ============================================================================

#[test]
fn test_empty_fragment() {
    let code = transform_dom(r#"<></>"#);
    // Empty fragment should produce minimal output
    assert!(!code.is_empty());
}

#[test]
fn test_fragment_with_children() {
    let code = transform_dom(r#"<><div>a</div><div>b</div></>"#);
    assert!(code.contains("template"));
}

#[test]
fn test_fragment_multiple_root_elements_declare_el_bindings() {
    // Regression: multi-root fragments must not merge into a single template output
    // (template() only returns the first root), and must not reference undeclared _el$ bindings.
    let code = transform_dom(r#"<><div class={a()}></div><div class={b()}></div></>"#);

    assert!(code.contains("a()"), "Output was:\n{code}");
    assert!(code.contains("b()"), "Output was:\n{code}");

    // Collect all _el$<n> references and ensure each has a corresponding `const _el$<n>`.
    let mut referenced: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    let bytes = code.as_bytes();
    let mut i = 0usize;
    while i + 4 < bytes.len() {
        if bytes[i] == b'_' && bytes[i + 1] == b'e' && bytes[i + 2] == b'l' && bytes[i + 3] == b'$'
        {
            let mut j = i + 4;
            if j < bytes.len() && bytes[j].is_ascii_digit() {
                while j < bytes.len() && bytes[j].is_ascii_digit() {
                    j += 1;
                }
                referenced.insert(code[i..j].to_string());
                i = j;
                continue;
            }
        }
        i += 1;
    }

    for id in referenced {
        assert!(
            code.contains(&format!("const {id}")),
            "Expected declaration for {id} in output:\n{code}"
        );
    }
}

#[test]
fn test_svg_element() {
    let code = transform_dom(r#"<svg><circle cx="50" cy="50" r="40" /></svg>"#);
    assert!(code.contains("svg"));
    assert!(code.contains("circle"));
}

/// An SVG child reached through a dynamic boundary becomes the root of its own
/// template. The runtime signature is `template(html, isImportNode, isSVG,
/// isMathML)` and the isSVG branch unwraps one `<svg>` level, so such a
/// template must be wrapped and must pass the flag as the THIRD argument.
/// Emitting it second sets isImportNode instead, leaving the element to be
/// parsed as HTML — it lands in the XHTML namespace as HTMLUnknownElement and
/// paints nothing.
#[test]
fn test_svg_child_template_root_is_namespaced() {
    let code = transform_dom(r#"<svg>{items.map(i => <line x1="0" y1="0" x2="10" y2="10" />)}</svg>"#);

    let line_tmpl = code
        .lines()
        .find(|l| l.contains("<line"))
        .expect("expected a template holding the <line> element");

    assert!(
        line_tmpl.contains("<svg>"),
        "SVG-child template must be wrapped in <svg> for the parser to namespace it:\n{code}"
    );
    assert!(
        line_tmpl.contains("false, true"),
        "isSVG is template()'s THIRD argument; got:\n{line_tmpl}"
    );
}

/// A template rooted at `<svg>` itself needs neither treatment: the HTML parser
/// already namespaces `<svg>` and its descendants, and setting isSVG would make
/// the runtime unwrap to the wrong node.
#[test]
fn test_svg_root_template_is_not_flagged() {
    let code = transform_dom(r#"<div>{cond && <svg><circle cx="1" cy="1" r="1" /></svg>}</div>"#);

    let svg_tmpl = code
        .lines()
        .find(|l| l.contains("<svg"))
        .expect("expected a template holding the <svg> element");

    assert!(
        !svg_tmpl.contains("false, true"),
        "a template rooted at <svg> must not set isSVG:\n{svg_tmpl}"
    );
}

#[test]
fn test_custom_element() {
    let code = transform_dom(r#"<my-element attr="value">content</my-element>"#);
    assert!(code.contains("my-element"));
}

#[test]
fn test_namespaced_attribute() {
    let code = transform_dom(
        r##"<svg xmlns:xlink="http://www.w3.org/1999/xlink"><use xlink:href="#id" /></svg>"##,
    );
    assert!(code.contains("xlink:href"));
}

#[test]
fn test_whitespace_handling() {
    let code = transform_dom(
        r#"<div>
        hello
        world
    </div>"#,
    );
    // Should handle whitespace appropriately
    assert!(code.contains("hello"));
}

#[test]
fn test_special_characters() {
    let code = transform_dom(r#"<div>&amp; &lt; &gt;</div>"#);
    // HTML entities should be preserved or properly escaped
    assert!(!code.is_empty());
}

// ============================================================================
// Import Generation
// ============================================================================

#[test]
fn test_dom_imports_template() {
    let code = transform_dom(r#"<div>hello</div>"#);
    assert!(code.contains("import"));
    assert!(code.contains("template"));
    assert!(code.contains("solid-js/web"));
}

#[test]
fn test_dom_imports_insert() {
    let code = transform_dom(r#"<div>{dynamic()}</div>"#);
    assert!(code.contains("insert"));
}

#[test]
fn test_dom_imports_effect() {
    let code = transform_dom(r#"<div class={dynamic()}>content</div>"#);
    assert!(code.contains("effect"));
}

#[test]
fn test_dom_imports_delegate_events() {
    let code = transform_dom(r#"<button onClick={handler}>click</button>"#);
    assert!(code.contains("delegateEvents"));
}

#[test]
fn test_ssr_imports() {
    let code = transform_ssr(r#"<div>{count()}</div>"#);
    assert!(code.contains("import"));
    assert!(code.contains("ssr"));
    assert!(code.contains("escape"));
}

#[test]
fn test_ssr_namespace_import_from_solid_web_adds_separate_helper_import() {
    let code = transform_ssr(
        r#"
        import * as Solid from "solid-js/web";
        <div>{count()}</div>
        "#,
    );

    assert!(
        !code.contains("* as Solid, {") && !code.contains("* as Solid , {"),
        "Should not merge named helpers into namespace import. Output was:\n{code}"
    );
    assert_eq!(
        code.matches("solid-js/web").count(),
        2,
        "Expected namespace import + separate helper import. Output was:\n{code}"
    );
}

#[test]
fn test_ssr_namespace_import_with_member_usage_keeps_separate_helper_import() {
    let code = transform_ssr(
        r#"
        import * as Solid from "solid-js/web";
        const docType = Solid.ssr("<!DOCTYPE html>");
        const stream = () => <>{docType}{children()}</>;
        "#,
    );

    assert!(
        !code.contains("* as Solid, {") && !code.contains("* as Solid , {"),
        "Should not merge named helpers into namespace import. Output was:\n{code}"
    );
    assert_eq!(
        code.matches("solid-js/web").count(),
        2,
        "Expected namespace import + separate helper import. Output was:\n{code}"
    );
}

#[test]
fn test_dom_source_map_generation() {
    let options = TransformOptions {
        filename: "input.jsx",
        source_map: true,
        ..TransformOptions::solid_defaults()
    };
    let result = transform(r#"<div>{x()}</div>"#, Some(options)).expect("the source parses");
    assert!(result.map.is_some(), "expected source map to be generated");
}

#[test]
fn test_ssr_source_map_generation() {
    let options = TransformOptions {
        generate: GenerateMode::Ssr,
        filename: "input.jsx",
        source_map: true,
        ..TransformOptions::solid_defaults()
    };
    let result = transform(r#"<div>{x()}</div>"#, Some(options)).expect("the source parses");
    assert!(result.map.is_some(), "expected source map to be generated");
}

// ============================================================================
// Regression Tests for Nested Dynamic Content
// ============================================================================

#[test]
fn test_dom_nested_dynamic_content() {
    // {x()} inside nested <span> should produce insert() without marker (single dynamic child)
    let code = transform_dom(r#"<div><span>{x()}</span></div>"#);

    // Template should have span without marker (single dynamic child optimization)
    assert!(
        code.contains("<span></span>"),
        "Template should have empty span (no marker for single dynamic child), got: {}",
        code
    );

    // Should walk to span element
    assert!(
        code.contains("firstChild"),
        "Should walk to span with firstChild, got: {}",
        code
    );

    // Should insert into span without marker argument
    assert!(
        code.contains("insert("),
        "Should have insert() call, got: {}",
        code
    );
    assert!(code.contains("x()"), "Should reference x(), got: {}", code);
}

#[test]
fn test_dom_two_siblings_with_events() {
    // Bug: second button should use firstChild.nextSibling not root.nextSibling
    let code = transform_dom(
        r#"<div><button onClick={() => 1}>A</button><button onClick={() => 2}>B</button></div>"#,
    );

    // Should have proper sibling traversal
    assert!(
        code.contains("firstChild"),
        "Should walk to first button, got: {}",
        code
    );
    // Second button should chain from first: firstChild.nextSibling
    assert!(
        code.contains("firstChild.nextSibling"),
        "Should walk to second button via firstChild.nextSibling, got: {}",
        code
    );
}

// ============================================================================
// JSX entities (Babel parity: native text raw, JS strings and attributes decoded)
// ============================================================================

#[test]
fn test_dom_native_text_keeps_entities_for_the_browser() {
    let code = transform_dom(r#"<p>a &mdash; &#9888; &amp; b</p>"#);
    assert!(
        code.contains("<p>a &mdash; &#9888; &amp; b</p>"),
        "Entities must reach the template raw, got: {}",
        code
    );
    assert!(
        !code.contains("&amp;mdash;") && !code.contains("&amp;amp;"),
        "`&` in JSX text must not be escaped again, got: {}",
        code
    );
}

#[test]
fn test_dom_native_text_beside_expression_keeps_entities() {
    let code = transform_dom(r#"<p>a &mdash; {x()} b &amp;</p>"#);
    assert!(
        code.contains("<p>a &mdash; <!> b &amp;</p>"),
        "Got: {}",
        code
    );
}

#[test]
fn test_dom_string_expression_in_text_is_still_escaped() {
    let code = transform_dom(r#"<p>{x()}</p>"#);
    assert!(!code.contains("&amp;"), "Got: {}", code);
}

#[test]
fn test_dom_component_children_are_decoded() {
    let code = transform_dom(r#"<Comp>a &mdash; &amp; &lt; b</Comp>"#);
    assert!(code.contains(r#"children: "a — & < b""#), "Got: {}", code);
}

#[test]
fn test_dom_component_string_prop_is_decoded() {
    let code = transform_dom(r#"<Comp title="a &mdash; &amp; b" />"#);
    assert!(code.contains(r#"title: "a — & b""#), "Got: {}", code);
}

#[test]
fn test_dom_fragment_text_is_decoded() {
    let code = transform_dom(r#"<>a &mdash; b &amp;</>"#);
    assert!(code.contains(r#""a — b &""#), "Got: {}", code);
}

#[test]
fn test_dom_static_attribute_is_decoded_then_escaped() {
    let code = transform_dom(r#"<p title="a &mdash; &amp; &quot; b">x</p>"#);
    assert!(
        code.contains(r#"title="a — &amp; &quot; b""#),
        "Got: {}",
        code
    );
}

#[test]
fn test_dom_static_inner_html_is_assigned_unescaped() {
    let code = transform_dom(r#"<div innerHTML="a &mdash; <b>" />"#);
    assert!(code.contains(r#"innerHTML = "a &mdash; <b>""#), "Got: {}", code);
}

#[test]
fn test_entity_decoding_forms() {
    // numeric, hex, named, and an unknown name left as written
    let code = transform_dom(r#"<Comp>&#9733; &#x2605; &copy; &unknown; &</Comp>"#);
    assert!(
        code.contains(r#"children: "★ ★ © &unknown; &""#),
        "Got: {}",
        code
    );
}

#[test]
fn test_ssr_native_text_keeps_entities_for_the_browser() {
    let code = transform_ssr(r#"<p>a &mdash; &amp; b</p>"#);
    assert!(code.contains("<p>a &mdash; &amp; b</p>"), "Got: {}", code);
    assert!(!code.contains("&amp;mdash;"), "Got: {}", code);
}

#[test]
fn test_ssr_component_children_and_props_are_decoded() {
    let code = transform_ssr(r#"<Comp title="a &mdash; b">x &mdash; y</Comp>"#);
    assert!(code.contains(r#"children: "x — y""#), "Got: {}", code);
    assert!(code.contains(r#"title: "a — b""#), "Got: {}", code);
}

#[test]
fn test_ssr_attribute_is_decoded_then_escaped() {
    let code = transform_ssr(r#"<p title="a &mdash; &amp; b">x</p>"#);
    assert!(code.contains(r#"title=\"a — &amp; b\""#), "Got: {}", code);
}

#[test]
fn test_ssr_fragment_text_does_not_double_escape() {
    let code = transform_ssr(r#"<>a &mdash; b</>"#);
    assert!(code.contains("a &mdash; b"), "Got: {}", code);
    assert!(!code.contains("&amp;mdash;"), "Got: {}", code);
}

#[test]
fn test_ssr_style_text_is_decoded() {
    // <style> is a raw-text element: the browser decodes nothing inside it
    let code = transform_ssr(r#"<style>a &gt; b {}</style>"#);
    assert!(code.contains("a > b"), "Got: {}", code);
}

// ============================================================================
// Source that does not parse
// ============================================================================

/// The parser gives back an empty program for source it cannot read. Passed on, that is
/// an empty module without a word: the caller has to be told instead.
#[test]
fn test_a_syntax_error_is_reported_with_its_place() {
    let source = "const a = <div>hi</div>;\nconst = ;\n";
    for generate in [GenerateMode::Dom, GenerateMode::Ssr] {
        let options = TransformOptions { generate, filename: "src/a.tsx", ..TransformOptions::solid_defaults() };
        let error = transform(source, Some(options)).err().expect("a syntax error is no result");
        assert!(error.starts_with("src/a.tsx:2:7: "), "names file, line and column: {error}");
        assert!(error.contains("const = ;"), "shows the line: {error}");
    }
}

#[test]
fn test_an_unclosed_tag_is_reported() {
    assert!(transform("const a = <div>hi;", None).is_err());
}

#[test]
fn test_the_column_counts_characters_not_bytes() {
    let error = transform("const ä = 'é'; const = ;", None).err().expect("a syntax error is no result");
    assert!(error.starts_with("input.jsx:1:22: "), "{error}");
}

#[test]
fn test_a_file_with_nothing_in_it_is_no_error() {
    assert!(transform("", None).is_ok());
    assert!(transform("// only a comment\n", None).is_ok());
}
