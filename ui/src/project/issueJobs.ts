export type Bot = {id:string;name:string};
export type IssueJob = {id:string;job:string;state:string;bot:string;chat:string;branch:string;pull:number|null;url:string|null};

export function linkedJob<T extends Pick<IssueJob,"id"|"state">>(jobs:T[],id:string) {
  return jobs.find(j=>j.id===id && j.state!=="stopped");
}

export const jobChat=(machine:string,chat:string)=>machine && !chat.includes("~") ? machine+"~"+chat : chat;
