// An answer of the server about a file, or why there is none.

import { useEffect, useState } from "react";
import { api, ApiError } from "../../api";
import { strings } from "../../strings";

export type Loaded<T> = { data: T } | { error: string } | null;

export function useJson<T>(url: string): Loaded<T> {
  const [loaded, setLoaded] = useState<{ url: string; value: Loaded<T> }>({ url, value: null });
  useEffect(() => {
    let alive = true;
    api.get<T>(url).then(
      (data) => alive && setLoaded({ url, value: { data } }),
      (error) => alive && setLoaded({ url, value: { error: error instanceof ApiError ? error.message : strings.files.unreachable } }),
    );
    return () => {
      alive = false;
    };
  }, [url]);
  return loaded.url === url ? loaded.value : null;
}
