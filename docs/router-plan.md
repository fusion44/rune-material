# Rune Router plan

Build `rune-router` in `crates/rune-router` as a standalone Cargo workspace member. Keep `rune-material` at the repository root. Share the lockfile, pinned Rune revision, patches, development environment and CI, not a dependency between the libraries. A separate repository can come later without changing imports. The router should work with a non-Material application; using Material must not require a router.

## Design

Borrow [go_router's distinction between direct and imperative navigation](https://pub.dev/documentation/go_router/latest/topics/Navigation-topic.html) and its [nested and stateful shells](https://pub.dev/documentation/go_router/latest/topics/Configuration-topic.html). Add desktop back/forward history. Prefer Rust functions and typed page identifiers over a global context. [Dioxus Router](https://docs.rs/dioxus-router/latest/dioxus_router/) is a reference for later typed destinations, not a dependency.

- Each application or window owns a router, constructed once, outside its view. Store route data and page identifiers or builders, never cached `El` trees. Navigation happens in handlers or application polling, not while building the view.
- The core handles locations, matches, history and access decisions without a GPU, async runtime or macros. The Rune adapter renders the selected page. Applications own data, event handlers, session validation and form models. Material owns navigation controls, adaptive layout and motion tokens.
- Separate the guard input `G` from the page type `P` in `Router<G, P>`. For example, `state.router.go("/dashboard", &state.auth)` borrows disjoint fields. A page can still read the entire app state. A guard may read roles, permissions and unsaved-change flags from an application-defined policy model.
- Resolve internal absolute paths, dynamic `:id` segments, terminal `*path` captures and queries. Decode values once, after splitting segments. Prefer static matches to parameters to wildcards. Child paths are relative to their parent. Unknown valid paths have a not-found outcome; invalid locations and external redirects are errors.
- `go` builds the configured parent-to-leaf page stack. `push` adds one page, `replace` changes the top, `pop` removes it without popping the root. `back` and `forward` restore previously visited stacks, not just paths. A new visit after Back discards forward history. Replacement does not add a visit. Resolve guards before changing the stack or history cursor, including on traversal.

## Access and authentication

1. Match the destination, apply global redirect policy, then inherited entry guards from parent to child. Re-resolve every redirect with cycle and length limits. Run the current page's exit check before committing an ordinary departure. Make denial, blocking, loading, missing routes and redirect errors distinguishable. Never build protected content while waiting for permission.
2. Guards return `Allow`, `Redirect`, `Deny` or `Pending`. A protected parent can require a valid session; a child can additionally require an admin role or per-resource permission. A guest-only login page can redirect signed-in users. Keep login and registration outside the protected subtree. A forbidden destination must not be added to history.
3. Model session restoration as loading, signed out or authenticated. Guards are synchronous and pure. The app performs I/O, updates policy state in a handler or poll, then calls `refresh` to retry pending navigation or recheck the active page. On expiry or role revocation, conceal protected content immediately. Revocation overrides unsaved-change vetoes. A blocked ordinary departure leaves the current page and history intact.
4. A login redirect can remember the original validated internal location, including query parameters. After login, `resume_or` rechecks guards and replaces the login entry with the intended destination or a fallback. Explicit logout clears private application data and calls `reset` to discard stacks, history and pending/remembered destinations. Never trust an arbitrary external return URL. Future stateful branches must also be cleared.
5. Guards control UI only. Servers must authorize every protected operation. The application owns credentials, refresh, session expiry, cache eviction and sensitive data disposal. Avoid secrets in locations and diagnostics.

## Delivery phases

### 1. Routing foundation

- Add the workspace crate, a headless core and a minimal Rune view adapter. Cover it in Cargo and Nix formatting, Clippy and test checks.
- Implement initial locations, route definitions, nested matching, decoded parameters, query lookup and not-found handling. Add stack and desktop history operations and capability queries.
- Include basic guard infrastructure now: global redirects, inherited entry guards, exit vetoes, pending/denied views, loop protection, refresh, remembered login destinations, resume and reset. Navigation failures must not partially commit history.
- Verify with deterministic matching, history and authentication tests plus a Rune runtime rendering test. Exercise cold start, nested authorization, interrupted login, Back/Forward, expiry and logout without real credentials or network services.

### 2. Material integration

- Build a navigation example with `NavigationRail`, `NavigationDrawer`, `TopAppBar` and a shared shell around a child outlet. Derive selection from the current match. Add keyboard and mouse shortcuts where Rune exposes them. Dismiss overlays before page navigation.
- Build a separate authentication example showing login, logout, session restoration and expiry, protected shells, role checks, return destinations and Back after logout. Keep the existing gallery independent.

### 3. Advanced navigation

- Support stateful shells with independent branch histories. Preserve the active branch's location when switching; keep form data application-owned. Recheck guards on branch activation and restoration.
- Add typed destinations through a trait, navigation results, resumable confirmation for blocked exits, state serialization/restoration, and platform deep-link and system-back adapters. Validate platform APIs and test real devices before claiming support.

### 4. Material navigation experience

- Add a Material navigation bar and adaptive rail/drawer/bar layouts. Expose transition direction and page identity in the router. Implement shared axis, fade through, fade and container transforms in Material using Rune motion primitives, with reverse and reduced-motion behavior.
- Verify focus and scroll restoration, resize behavior, interaction and snapshots. Verify Android lifecycle, accessibility and system navigation on device.

### 5. Developer experience

- Add optional route derives, configuration diagnostics, navigation tracing with sensitive values excluded, and cookbook examples. Keep ordinary Rust builders supported and avoid mandatory code generation.
