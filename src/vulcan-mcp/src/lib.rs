// SPDX-License-Identifier: GPL-3.0-only
//! The MCP server of the control layer: it serves every control function as one MCP tool on a
//! local port, behind an access key, so scripts and other programs can drive the application.

mod serve;

pub use serve::McpServer;

#[cfg(test)]
mod tests;
