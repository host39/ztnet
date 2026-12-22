import "@app/app.css";
import { AppView } from "@app/app";
import { applyLook, readLook } from "@app/theme";
import { StrictMode } from "react";
import { createRoot } from "react-dom/client";

applyLook(readLook());
const root = document.getElementById("root");
if (root) {
  createRoot(root).render(
    <StrictMode>
      <AppView />
    </StrictMode>
  );
}
