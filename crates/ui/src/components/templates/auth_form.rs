use sycamore::prelude::*;

use crate::components::{
    common::ScreenWrapper,
    features::auth::form_tabs::*,
    pages::{login_panel::*, register_panel::*},
};

#[component]
pub fn AuthForm() -> View {
    let screen_wrapper = use_context::<ScreenWrapper>();
    // Preserve partially filled forms between tabs, release them when signed in.
    let visible = create_selector(move || screen_wrapper.is_auth());

    view! {
        (if visible.get() {
            view! {
                div(class="container active") {
                    FormTabs()
                    LoginPanel(is_active=(move || screen_wrapper.is_login()).into())
                    RegisterPanel(is_active=(move || screen_wrapper.is_register() || screen_wrapper.is_register_confirm()).into())
                }
            }
        } else { view! {} })
    }
}
