/* A project's things in one box: those with pictures or a clip on one side, the rest on the other. With
   only one kind, that side is the whole box. */
import type { Answer, Thing } from "./model";
import { PictureItem } from "./PictureItem";
import { PlainItem } from "./PlainItem";

export function ItemsBox({ things, flash, onAnswered }: { things: Thing[]; flash: string; onAnswered: Answer }) {
  const pics = things.filter((t) => t.media.length), plain = things.filter((t) => !t.media.length);
  return (
    <div class={"rv-items" + (pics.length && plain.length ? " two" : "")} hidden={!things.length}>
      <div class="rv-col" hidden={!pics.length}>
        {pics.map((t) => <PictureItem key={t.key} thing={t} flash={flash === t.key} onAnswered={onAnswered} />)}
      </div>
      <div class="rv-col" hidden={!plain.length}>
        {plain.map((t) => <PlainItem key={t.key} thing={t} flash={flash === t.key} onAnswered={onAnswered} />)}
      </div>
    </div>
  );
}
