package register

import (
	"context"
	"errors"
	"io"
	"strings"
)

// App is one client this platform's writers support, and the state of a server's entry in it.
type App struct {
	ID       string `json:"id"`
	Path     string `json:"path"`
	Detected string `json:"detected,omitempty"` // what shows the app is installed; empty if not found
	// State is available (no entry yet), configured, unreadable,
	// or "different launch command|arguments|settings" for an entry with this name that launches something else.
	State string `json:"state"`
}

// Lookup reads every supported client's config without changing anything.
func Lookup(ctx context.Context, name, command string, launch []string, bundle []byte, offline bool, notice io.Writer) ([]App, error) {
	if !idPattern.MatchString(name) || command == "" {
		return nil, errors.New("invalid server name or empty launcher")
	}
	found, err := discover(ctx, bundle, offline, notice)
	if err != nil {
		return nil, err
	}
	s := server{name, command, launch}
	var list []App
	for _, id := range sortedKeys(found.targets) {
		if t := found.targets[id]; supported(t.c) {
			list = append(list, App{ID: id, Path: t.path, Detected: t.detected, State: stateOf(t, s)})
		}
	}
	return list, nil
}

// Different reports whether an App state is an entry with this name that launches something else.
func Different(state string) bool { return strings.HasPrefix(state, "different ") }

// Registered lists the supported apps that have an entry named name, whatever it launches,
// such as another tool's server that conflicts with this one.
func Registered(ctx context.Context, name string, bundle []byte, offline bool, notice io.Writer) ([]App, error) {
	if !idPattern.MatchString(name) {
		return nil, errors.New("invalid server name")
	}
	found, err := discover(ctx, bundle, offline, notice)
	if err != nil {
		return nil, err
	}
	var list []App
	for _, id := range sortedKeys(found.targets) {
		if t := found.targets[id]; supported(t.c) && registeredIn(t, name) {
			list = append(list, App{ID: id, Path: t.path, Detected: t.detected, State: "registered"})
		}
	}
	return list, nil
}
