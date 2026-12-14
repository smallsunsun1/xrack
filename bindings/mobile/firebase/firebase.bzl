"""Compatibility for the previous Firebase adapter load path."""

load("//bindings/sdk/android/firebase:firebase.bzl", _adapter = "xrack_firebase_adapter")

xrack_firebase_adapter = _adapter
