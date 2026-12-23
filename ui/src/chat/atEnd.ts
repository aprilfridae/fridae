/* A chat that is at its end stays there while it grows. The page also moves by itself: when the chat gets shorter (a
   thought folds away) or its window taller, the browser puts it back to the new end. That is not the reader, however far from the end it is by the time it is
   looked at: more may have been written since. */
type Move = {
  following: boolean;   /* the chat was being kept at its end */
  readerUp: boolean;    /* the reader has just scrolled up */
  sliding: boolean;     /* it is on its way to the end, after Jump to latest, and is put right once it is there */
  resized: boolean;     /* the chat has just got shorter, or its window taller */
  gap: number;          /* how far from the end it is now, in px */
};

/** Whether the browser made this move, so the chat goes on being kept at its end. */
export const byBrowser = (m: Move): boolean =>
  m.following && !m.readerUp && (m.sliding || m.resized || m.gap <= 2);
