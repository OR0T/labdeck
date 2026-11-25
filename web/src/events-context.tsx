import { createContext, useContext, useEffect, useMemo, useSyncExternalStore, type ReactNode } from "react";
import { EventsClient, type EventsState } from "./events";

const Context = createContext<EventsClient | null>(null);

/** Keeps one live connection for as long as the signed-in app is on screen. */
export function EventsProvider({ children }: { children: ReactNode }) {
  const client = useMemo(() => new EventsClient(), []);
  useEffect(() => {
    client.start();
    // Phones suspend background tabs and drop their sockets; reconnect on return.
    const wake = () => {
      if (document.visibilityState === "visible") client.wake();
    };
    document.addEventListener("visibilitychange", wake);
    window.addEventListener("online", wake);
    return () => {
      document.removeEventListener("visibilitychange", wake);
      window.removeEventListener("online", wake);
      client.stop();
    };
  }, [client]);
  return <Context.Provider value={client}>{children}</Context.Provider>;
}

export function useEventsClient(): EventsClient {
  const client = useContext(Context);
  if (!client) throw new Error("useEventsClient outside EventsProvider");
  return client;
}

/** The latest tmux listing and whether the connection is up. */
export function useEvents(): EventsState {
  const client = useEventsClient();
  return useSyncExternalStore(client.subscribe, client.getState);
}
