/** Waits until the browser has shown what is on the page now. */
export const painted = () => new Promise((resolve) => requestAnimationFrame(() => setTimeout(resolve)));

/** The files that are dropped by `event`, with those in dropped folders, as pairs of path and file. */
export const droppedFiles = async (event) => {
  const files = [];
  const collect = async (entry) => {
    if (entry.isFile) {
      const file = await new Promise((resolve, reject) => entry.file(resolve, reject));
      files.push([entry.fullPath, file]);
      return;
    }
    const reader = entry.createReader();
    // Tells of some entries at a time.
    for (;;) {
      const entries = await new Promise((resolve, reject) => reader.readEntries(resolve, reject));
      if (entries.length === 0) {
        return;
      }
      await Promise.all(entries.map(collect));
    }
  };
  // Only there until the event has been handled, which is until the first wait.
  const entries = Array.from(event.dataTransfer.items, (item) => item.webkitGetAsEntry()).filter(Boolean);
  await Promise.all(entries.map(collect));

  return files;
};
