#!/usr/bin/env node
// Entry point for the `harvestlock` binary. Kept apart from cli.ts so that
// importing the library (tests, other tools) never runs the CLI.
import { run } from "./cli.ts";

process.exitCode = await run(process.argv.slice(2));
