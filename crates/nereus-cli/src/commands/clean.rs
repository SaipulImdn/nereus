//! `nereus clean`

use std::io::Write;
use std::process::ExitCode;

use crate::cli::RemovalArgs;
use crate::commands::execute;
use crate::context::Context;

pub(crate) fn run(
    ctx: &Context,
    args: RemovalArgs,
    out: &mut dyn Write,
) -> anyhow::Result<ExitCode> {
    writeln!(out, "Scanning caches and logs...")?;
    let plan = nereus_cleaner::scan(&ctx.dirs, &ctx.config.clean.exclude);
    execute::confirm_and_remove(
        ctx,
        &plan,
        nereus_cleaner::allowed_roots(&ctx.dirs),
        args,
        out,
    )
}
