//go:build release && !wrappedtest

package main

const wrappedTestBuild = false

// Releases have no test Wrapped: its flags are ignored like any unknown one.
func wrappedTestFlag(string) bool { return false }
