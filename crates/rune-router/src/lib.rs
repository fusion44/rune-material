//! Application-owned navigation with synchronous access checks.
//!
//! Store a [`Router`] alongside the data its guards need. Pass the current policy
//! to every navigation operation and call [`Router::refresh`] after it changes.
//! Use [`Router::reset`] on logout and clear sensitive application data separately.
//! UI guards do not replace authorization on the server.
//!
//! ```
//! use rune_router::{GuardResult, Route, Router, Screen};
//!
//! let signed_in = false;
//! let mut router = Router::new(vec![
//!     Route::new("/login", "Login"),
//!     Route::new("/projects", "Projects")
//!         .guard(|signed_in: &bool, _| if *signed_in {
//!             GuardResult::Allow
//!         } else {
//!             GuardResult::Login("/login".into())
//!         })
//!         .child(Route::new(":id", "Project")),
//! ], "/projects/42?tab=members", &signed_in)?;
//! assert_eq!(router.location(), Some("/login"));
//!
//! let signed_in = true;
//! router.resume_or("/projects", &signed_in)?;
//! let Screen::Page(page, route) = router.screen(&signed_in) else { panic!() };
//! assert_eq!(*page, "Project");
//! assert_eq!(route.param("id"), Some("42"));
//! assert_eq!(route.query("tab"), Some("members"));
//! # Ok::<(), rune_router::RouteError>(())
//! ```
//!
//! With the default `rune` feature, use `Page<AppState>` instead of page IDs
//! and call `router.build(state, &state.policy)` in the Rune view. Disable
//! default features for the headless core.

#[cfg(feature = "rune")]
mod adapter;
mod destination;
mod history;
mod matcher;
#[cfg(feature = "rune")]
mod page_memory;
mod platform;
mod router;
mod shell;

#[cfg(feature = "rune")]
pub use adapter::Page;
pub use destination::{Destination, encode_query_value, encode_segment};
pub use matcher::{Route, RouteState};
#[cfg(feature = "rune")]
pub use page_memory::PageMemory;
#[cfg(feature = "rune")]
pub use platform::handle_key;
pub use platform::{DeepLink, system_back};
pub use router::{GuardResult, NavigationDirection, Outcome, PageId, RouteError, Router, Screen};
pub use shell::StatefulShell;
