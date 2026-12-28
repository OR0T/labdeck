import type { ReactNode } from "react";
import { Navigate, Route } from "react-router-dom";
import { later } from "../later";
import { KeptApart } from "../Mishap";

// Each screen is fetched when first opened, so the first paint stays small.
const Sessions = later(() => import("./Sessions"));
const SessionView = later(() => import("./SessionView"));
const Files = later(() => import("../files/Files"));
const Machine = later(() => import("../machine/Machine"));
const Reviews = later(() => import("../reviews/Reviews"));
const ReviewFrame = later(() => import("../reviews/ReviewFrame"));
const Papers = later(() => import("../papers/Papers"));
const Reader = later(() => import("../papers/Reader"));
const OpenInReader = later(async () => ({ default: (await import("../papers/Papers")).OpenInReader }));
const FileView = later(() => import("../files/FileView"));
const Programs = later(() => import("../programs/Programs"));
const ProgramView = later(() => import("../programs/ProgramView"));
const WorkspaceView = later(() => import("../programs/WorkspaceView"));
const Agents = later(() => import("../agents/Agents"));
const Settings = later(async () => ({ default: (await import("./Settings")).Settings }));

/** Every screen of the app, for whatever frames them: a shell, or a window of the desktop. */
export function screenRoutes(onSignedOut: () => void): ReactNode {
  return (
    <Route element={<KeptApart />}>
      {/* The sessions are where the app starts. */}
      <Route index element={<Navigate to="/sessions" replace />} />
      <Route path="sessions" element={<Sessions />} />
      <Route path="s/:session" element={<SessionView />} />
      <Route path="files" element={<Files />} />
      <Route path="files/view" element={<FileView />} />
      <Route path="machine" element={<Machine />} />
      <Route path="reviews" element={<Reviews />} />
      <Route path="reviews/open" element={<ReviewFrame />} />
      <Route path="papers" element={<Papers />} />
      <Route path="papers/view" element={<Reader />} />
      <Route path="papers/open" element={<OpenInReader />} />
      <Route path="programs" element={<Programs />} />
      <Route path="programs/w/:id" element={<WorkspaceView />} />
      <Route path="programs/view" element={<ProgramView />} />
      <Route path="agents" element={<Agents />} />
      <Route path="settings" element={<Settings onSignedOut={onSignedOut} />} />
      <Route path="*" element={<Navigate to="/sessions" replace />} />
    </Route>
  );
}
