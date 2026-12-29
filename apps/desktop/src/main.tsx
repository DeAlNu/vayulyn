import React from "react";
import ReactDOM from "react-dom/client";
import App from "./App";
import { api } from "./api";
import "./index.css";

interface BoundaryState {
  hasError: boolean;
  message: string;
}

class ErrorBoundary extends React.Component<
  { children: React.ReactNode },
  BoundaryState
> {
  constructor(props: { children: React.ReactNode }) {
    super(props);
    this.state = { hasError: false, message: "" };
  }

  static getDerivedStateFromError(error: Error): BoundaryState {
    return { hasError: true, message: error?.message || String(error) };
  }

  componentDidCatch(error: Error, info: React.ErrorInfo) {
    void api.logFrontendEvent(
      "ERROR",
      "ui",
      `React render error: ${error?.message || String(error)}`,
      `${error?.stack || ""}\n${info?.componentStack || ""}`
    );
  }

  render() {
    if (this.state.hasError) {
      return (
        <div className="flex h-screen w-screen flex-col items-center justify-center bg-[#f8f9fa] p-6 text-center text-[#111318]">
          <div className="max-w-md rounded-lg border border-[#e4e6ea] bg-white p-6 shadow-sm">
            <h1 className="text-sm font-semibold">
              Vayulyn recovered from a UI display error
            </h1>
            <p className="mt-2 break-all font-mono text-xs text-[#b91c1c]">
              {this.state.message}
            </p>
            <p className="mt-2 text-xs text-[#4b5260]">
              Details were automatically saved to <code>vayulyn.log</code>.
            </p>
            <button
              type="button"
              onClick={() => window.location.reload()}
              className="mt-4 rounded-md bg-[#18181b] px-4 py-1.5 text-xs font-medium text-white hover:bg-[#27272a]"
            >
              Reload Interface
            </button>
          </div>
        </div>
      );
    }
    return this.props.children;
  }
}

ReactDOM.createRoot(document.getElementById("root")!).render(
  <React.StrictMode>
    <ErrorBoundary>
      <App />
    </ErrorBoundary>
  </React.StrictMode>
);
