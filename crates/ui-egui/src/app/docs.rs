// SPDX-License-Identifier: GPL-3.0-or-later
//! The pages of the documentation the app links to, and the address they are on.
//!
//! Every link names a [`DocsPage`], so this file is the only list of them. The docs site checks
//! the same list (`crates/ui-egui/assets/docs-pages.txt`) before it is published. The address
//! is the user's own setting: a workspace, an agent or a script cannot change it.

use egui::os::OperatingSystem;
use lunarschem_hdl::{MissingTool, missing_tool};

use crate::app::LunarSchemUi;
use crate::components::docs_link::DocsLink;

/// Where the documentation is, unless the user chose another address.
pub const DOCS_ADDRESS: &str = "https://docs.lunareda.org";

const MAX_ADDRESS_LEN: usize = 2048;

/// The computer that the install steps are for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum System {
    MacOs,
    Windows,
    Linux,
    /// One without a page of its own, or not known. The overview lists the pages.
    #[default]
    Other,
}

/// A page, or a part of one, that the app links to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DocsPage {
    Home,
    /// How to install the programs LunarSchem runs.
    Tools,
    /// The same for the web app, which reaches them over the Local Bridge.
    WebTools,
    Bridge,
    Pdk,
    Agents,
    Ngspice,
    /// Magic, KLayout and Netgen.
    LayoutTools,
    /// Icarus Verilog, Verilator and GHDL.
    HdlSimulators,
    Yosys,
    Verible,
    Cocotb,
    Librelane,
    /// OpenVAF and the C compiler.
    VerilogA,
}

impl DocsPage {
    #[cfg(test)]
    const ALL: [Self; 14] = [
        Self::Home,
        Self::Tools,
        Self::WebTools,
        Self::Bridge,
        Self::Pdk,
        Self::Agents,
        Self::Ngspice,
        Self::LayoutTools,
        Self::HdlSimulators,
        Self::Yosys,
        Self::Verible,
        Self::Cocotb,
        Self::Librelane,
        Self::VerilogA,
    ];

    /// The words of the link.
    const fn label(self) -> &'static str {
        match self {
            Self::Home => "Documentation",
            Self::Tools => "How to install these tools",
            Self::WebTools => "How to use your own tools",
            Self::Bridge => "How to start the bridge",
            Self::Pdk => "How to set up a PDK",
            Self::Agents => "How to connect an AI agent",
            _ => "Install steps",
        }
    }

    fn path(self, system: System) -> String {
        let section = match self {
            Self::Home => return "/".to_owned(),
            Self::WebTools => return "/toolchains/web/".to_owned(),
            Self::Bridge => return "/toolchains/web/#start-the-bridge".to_owned(),
            Self::Pdk => return "/guides/pdks/".to_owned(),
            Self::Agents => return "/guides/agents/".to_owned(),
            // The Windows page has no steps for these two.
            Self::Verible | Self::Cocotb if system == System::Windows => "",
            Self::Tools => "",
            Self::Ngspice => "#ngspice",
            Self::LayoutTools => "#layout-tools",
            Self::HdlSimulators => "#verilog-and-vhdl",
            Self::Yosys => "#yosys",
            Self::Verible => "#verible",
            Self::Cocotb => "#cocotb",
            Self::Librelane => "#librelane",
            Self::VerilogA => "#verilog-a-and-c-models",
        };
        match system {
            System::MacOs => format!("/toolchains/macos/{section}"),
            System::Windows => format!("/toolchains/windows/{section}"),
            System::Linux => format!("/toolchains/linux/{section}"),
            System::Other => "/toolchains/".to_owned(),
        }
    }

    /// The page that helps with a failure, when the message says that something is not installed.
    pub(crate) fn for_message(message: &str) -> Option<Self> {
        let says = |words: &str| message.contains(words);
        if let Some(tool) = missing_tool(message) {
            return Some(match tool {
                MissingTool::Simulator => Self::HdlSimulators,
                MissingTool::Yosys => Self::Yosys,
                MissingTool::Verible => Self::Verible,
                MissingTool::Cocotb => Self::Cocotb,
                MissingTool::Librelane => Self::Librelane,
            });
        }
        if says(crate::sim::failure::NO_OSDI) || says("failed to launch OpenVAF") {
            Some(Self::VerilogA)
        } else if says(crate::sim::failure::NO_PDK) {
            Some(Self::Pdk)
        } else if lunarschem_sim::install_guide::is_ngspice_missing(message) {
            Some(Self::Ngspice)
        } else if ["Magic", "Netgen", "KLayout"]
            .iter()
            .any(|tool| says(&format!("{tool} was not found")))
        {
            Some(Self::LayoutTools)
        } else {
            None
        }
    }
}

/// The address of the documentation, and what is typed for it in Preferences.
#[derive(Debug, Clone, Default)]
pub struct DocsLinks {
    /// `None` uses [`DOCS_ADDRESS`], which an update of the app can then change.
    address: Option<String>,
    system: System,
    pub(crate) draft: Option<String>,
    pub(crate) error: Option<&'static str>,
    /// Opened with the next frame, for a command that has no window at hand.
    pub(crate) open_next: Option<DocsPage>,
}

impl DocsLinks {
    /// The address in use, without a slash at its end.
    #[must_use]
    pub fn address(&self) -> &str {
        self.address.as_deref().unwrap_or(DOCS_ADDRESS)
    }

    /// The user's own address, to keep with the preferences.
    #[must_use]
    pub fn own_address(&self) -> Option<&str> {
        self.address.as_deref()
    }

    /// Use the address `text`; an empty one goes back to [`DOCS_ADDRESS`].
    ///
    /// # Errors
    /// Says what an address needs. The one in use stays.
    pub fn set_address(&mut self, text: &str) -> Result<(), &'static str> {
        self.address = parse_address(text)?.filter(|a| a != DOCS_ADDRESS);
        self.draft = None;
        self.error = None;
        Ok(())
    }

    /// Go back to [`DOCS_ADDRESS`].
    pub fn reset_address(&mut self) {
        self.address = None;
        self.draft = None;
        self.error = None;
    }

    #[must_use]
    pub fn url(&self, page: DocsPage) -> String {
        format!("{}{}", self.address(), page.path(self.system))
    }

    pub(crate) fn link(&self, page: DocsPage) -> DocsLink {
        DocsLink::new(page.label(), self.url(page))
    }

    /// A link to the install steps, when `message` says that something is not installed.
    pub(crate) fn link_for(&self, message: &str) -> Option<DocsLink> {
        DocsPage::for_message(message).map(|page| self.link(page))
    }
}

/// `text` as an address to put a page's path after. `None` for an empty text.
fn parse_address(text: &str) -> Result<Option<String>, &'static str> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(None);
    }
    let (scheme, rest) = text.split_once("://").unwrap_or_default();
    if !["http", "https"].contains(&scheme.to_ascii_lowercase().as_str()) {
        return Err("Start the address with https:// or http://.");
    }
    let rest = rest.split(['?', '#']).next().unwrap_or_default();
    let host = rest.split('/').next().unwrap_or_default();
    let plain = |c: char| !c.is_whitespace() && !c.is_control() && c != '\\';
    if host.is_empty()
        || host.contains('@')
        || !rest.chars().all(plain)
        || text.len() > MAX_ADDRESS_LEN
    {
        return Err("This is not a web address.");
    }
    let rest = rest.trim_end_matches('/');
    Ok(Some(format!("{}://{rest}", scheme.to_ascii_lowercase())))
}

impl LunarSchemUi {
    /// Once a frame: note which computer the install steps are for, and open what a command asked
    /// for.
    pub(crate) fn settle_docs_links(&mut self, ctx: &egui::Context) {
        // The tools of a served page are on the computer that serves it.
        let served = self.web_sim.as_ref().is_some_and(|web| web.served);
        self.docs.system = match ctx.os() {
            _ if served => System::Other,
            OperatingSystem::Mac => System::MacOs,
            OperatingSystem::Windows => System::Windows,
            OperatingSystem::Nix => System::Linux,
            _ => System::Other,
        };
        if let Some(page) = self.docs.open_next.take() {
            ctx.open_url(egui::OpenUrl::new_tab(self.docs.url(page)));
        }
    }

    /// The page for Preferences > Tools.
    pub(crate) fn tools_docs_page(&self) -> DocsPage {
        if self.in_browser_only() {
            DocsPage::WebTools
        } else {
            DocsPage::Tools
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::{DOCS_ADDRESS, DocsLinks, DocsPage, System};

    /// The docs site keeps a copy of this file and checks each line of it, so that no page or
    /// heading the app links to goes away. A change here goes there too, as new lines: versions
    /// of the app already installed keep the old ones.
    #[test]
    fn the_list_for_the_docs_site_names_every_page_the_app_links_to() {
        let mut paths = BTreeSet::new();
        for system in [System::MacOs, System::Windows, System::Linux, System::Other] {
            paths.extend(DocsPage::ALL.map(|page| page.path(system)));
        }
        let listed: BTreeSet<String> = include_str!("../../assets/docs-pages.txt")
            .lines()
            .filter(|line| line.starts_with('/'))
            .map(str::to_owned)
            .collect();
        assert_eq!(listed, paths);
    }

    #[test]
    fn an_address_of_the_users_own_goes_before_every_page() -> Result<(), &'static str> {
        let mut docs = DocsLinks::default();
        assert_eq!(
            docs.url(DocsPage::Pdk),
            format!("{DOCS_ADDRESS}/guides/pdks/")
        );
        for typed in [
            "http://127.0.0.1:4321/lunar",
            " HTTP://127.0.0.1:4321/lunar/ ",
            "http://127.0.0.1:4321/lunar/?q=1#top",
        ] {
            docs.set_address(typed)?;
            assert_eq!(
                docs.url(DocsPage::Pdk),
                "http://127.0.0.1:4321/lunar/guides/pdks/"
            );
        }
        for refused in [
            "javascript://x/%0aalert(1)",
            "javascript:alert(1)",
            "file:///etc/hosts",
            "docs.lunareda.org",
            "https://",
            "https://docs.lunareda.org@elsewhere.org",
            "https://a b.org",
        ] {
            assert!(docs.set_address(refused).is_err(), "{refused}");
        }
        assert_eq!(docs.address(), "http://127.0.0.1:4321/lunar");
        // The built-in address is not kept, so that an update can change it.
        docs.set_address("https://docs.lunareda.org/")?;
        assert_eq!(docs.own_address(), None);
        Ok(())
    }

    #[test]
    fn a_failure_links_to_the_steps_for_what_is_missing() {
        let summary = crate::sim::failure::failure_summary;
        let osdi = summary("Error opening osdi lib \"/pdk/psp103.osdi\": no such file\n");
        let pdk = summary("Error: Cannot read environmental variable PDK_ROOT\n");
        for (message, page) in [
            (osdi.as_str(), Some(DocsPage::VerilogA)),
            (pdk.as_str(), Some(DocsPage::Pdk)),
            (
                "ngspice executable `ngspice` not found",
                Some(DocsPage::Ngspice),
            ),
            (
                "Magic was not found (set MAGIC_BIN to its path). Install it, or simulate the schematic.",
                Some(DocsPage::LayoutTools),
            ),
            ("Error: singular matrix", None),
        ] {
            assert_eq!(DocsPage::for_message(message), page, "{message}");
        }
    }
}
