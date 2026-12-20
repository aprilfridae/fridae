import json, os, tempfile, unittest
from pathlib import Path
from unittest.mock import patch
from urllib.parse import urlparse,parse_qs

from rbxpromo import publish, signin, soundtrack

class Accounts(unittest.TestCase):
    def setUp(self):
        tmp=tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.folder=Path(tmp.name)
        env=patch.dict(os.environ,FRIDAE_SHORTS_CONNECTIONS_FILE=str(self.folder/'accounts.json'),
                       FRIDAE_ELEVENLABS_FILE=str(self.folder/'el.json'),ELEVENLABS_API_KEY="")
        env.start(); self.addCleanup(env.stop)
        self.config={'origin':'https://example.org','youtube':{'client_id':'google','client_secret':'private'},
            'tiktok':{'client_id':'short','client_secret':'private'},'instagram':{'client_id':'ig','client_secret':'private','config_id':'123456'}}
        self.save()
    def save(self):
        (self.folder/'shorts-login.json').write_text(json.dumps(self.config))
    def begin(self,p):
        return signin.begin(p,'s'*40,'v'*64)
    def test_setup_and_providers(self):
        for name,domain in [('youtube','accounts.google.com'),('instagram','www.facebook.com'),('tiktok','www.tiktok.com'),('elevenlabs','elevenlabs.io')]:
            result=self.begin(name)
            self.assertNotIn('private',str(result))
            u=urlparse(result['url']);self.assertEqual(u.hostname,domain)
            q=parse_qs(u.query)
            self.assertEqual(q['state'],['s'*40])
            self.assertEqual(q['redirect_uri'],['https://example.org/shorts/callback'])
            if name in ('youtube','elevenlabs'):self.assertEqual(q['code_challenge_method'],['S256'])
        self.config['origin']='http://example.org';self.save()
        with self.assertRaises(ValueError): self.begin('youtube')
    def complete(self,platform,responses,owner=''):
        with patch.object(signin,'request_json',side_effect=responses):
            data=signin.finish(platform,'auth-code','v'*64,owner)
            self.assertNotIn('secret-value',str(data))
            self.assertTrue(data['ok'])
    def test_channel_stays_bound_and_refreshes(self):
        channel={'items':[{'id':'123','snippet':{'title':'My channel','customUrl':'@test'}}]}
        self.complete('youtube',[{'access_token':'secret-value','refresh_token':'long','expires_in':2},channel])
        c=publish._load_conn_store()[0][0]
        self.assertNotIn('secret-value',str(publish.list_connections()))
        self.assertEqual(c['handle'],'@test')
        with patch.object(signin,'request_json',return_value={'access_token':'new','expires_in':3600}):
            updated=signin.fresh(c)
        self.assertEqual(updated['access_token'],'new')
        self.assertEqual(updated['refresh_token'],'long')
        self.complete('youtube',[{'access_token':'renewed'},channel])
        self.assertEqual(len(publish.list_connections()),1)
        channel['items'][0]['id']='diff'
        with self.assertRaises(ValueError):
            self.complete('youtube',[{'access_token':'other'},channel],c['id'])
        self.assertEqual(publish._load_conn_store()[0][0]['access_token'],'renewed')
    def test_tiktok_rotating_tokens(self):
        self.complete('tiktok',[{'access_token':'secret-value','refresh_token':'first','expires_in':2,'open_id':'tt'},
                                 {'data':{'user':{'display_name':'Channel','open_id':'tt'}}}])
        c=publish._load_conn_store()[0][0]
        with patch.object(signin,'request_json',return_value={'access_token':'new','refresh_token':'rotated','expires_in':3000}) as fetch:
            signin.fresh(c); signin.fresh(c)
            self.assertEqual(fetch.call_count,1)
        self.assertEqual(publish._load_conn_store()[0][0]['refresh_token'],'rotated')
    def test_meta_uses_real_account_id(self):
        self.complete('instagram',[{'access_token':'secret-value'},{'client_business_id':'biz'},
                      {'data':[{'id':'234','username':'test_ig'}]}])
        self.assertEqual(publish._load_conn_store()[0][0]['ig_user_id'],'234')
    def test_audio_opt_in_and_cache(self):
        args={'prompt':'short click','duration_seconds':1.5}
        with patch.object(soundtrack,'audio_request',return_value=b'ID3'+b'x'*4096) as send,patch('rbxpaths.plugin_enabled',return_value=True),patch('rbxpaths.WORK',str(self.folder/'work')):
            (self.folder/'el.json').write_text(json.dumps({'api_key':'secret-value'}))
            with self.assertRaises(ValueError): soundtrack.generate('sound_effect',args)
            send.assert_not_called()
            signin.audio_settings({'sound_effect':True})
            a=soundtrack.generate('sound_effect',args)
            self.assertTrue(Path(a['path']).exists())
            self.assertEqual(soundtrack.generate('sound_effect',args)['path'],a['path'])
            self.assertEqual(send.call_count,1)
            with self.assertRaises(ValueError): soundtrack.generate('music',args)
            signin.audio_settings({'music':True})
            song=soundtrack.generate('music',dict(args,duration_seconds=30))
            self.assertNotEqual(song['path'],a['path'])
            self.assertEqual(send.call_args.args[1]['music_length_ms'],30000)
            self.assertTrue(send.call_args.args[1]['force_instrumental'])
            self.assertNotIn('secret-value',str(song))
    def test_creative_link_and_disconnect(self):
        self.complete('elevenlabs',[{'access_token':'secret-value','refresh_token':'rotate','expires_in':3600}])
        self.assertTrue(signin.status()['creative'])
        self.assertNotIn('secret-value',str(signin.status()))
        signin.disconnect()
        self.assertFalse(signin.status()['creative'])
    def test_removed_browser_account_is_not_used(self):
        self.complete("tiktok",[{"access_token":"token","open_id":"test","expires_in":3600},
                                {"data":{"user":{"display_name":"A","open_id":"test"}}}])
        saved=publish._load_conn_store()[0][0]
        (self.folder/"accounts.json").write_text('{"accounts":[]}')
        with self.assertRaises(publish._AuthExpiredError): signin.fresh(saved)

    def test_creative_asset_has_no_grant_header(self):
        from rbxpromo import creative
        with patch.object(creative,'build_opener') as builder:
            response=builder.return_value.open.return_value.__enter__.return_value
            response.headers.get_content_type.return_value="audio/mpeg"
            response.read.return_value=b'ID3'
            self.assertIsNone(creative.fetch_audio({"audio_url":"https://bad-elevenlabsusercontent.com/clip"}))
            builder.assert_not_called()
            self.assertEqual(creative.fetch_audio({"url":"https://elevenlabsusercontent.com/clip?signature=test"}),b'ID3')
            self.assertFalse(builder.return_value.open.call_args.args[0].has_header("Authorization"))

    def test_budgeted_music_jobs_stay_pollable(self):
        import rbxkit_mcp as kit, threading, time
        from rbxpromo import tool
        done=threading.Event()
        def slow(args,on_progress):
            done.wait(2)
            return {"path":"cue.mp3"}
        for kind in ("music","sound_effect"):
            done.clear()
            with patch.dict(tool.ACTIONS,{kind:slow}),patch.object(kit,"PROMO_SYNC_SECONDS",0),patch.object(kit,"_start_job",side_effect=AssertionError("lost job")):
                res=kit._budgeted("rbx_promo",kit.t_promo,dict(action=kind,prompt="test"),time.monotonic()+20)
                done.set()
                job=json.loads(res["content"][0]["text"])["job"]
                reply=kit.t_promo(dict(action="job",id=job))
                self.assertIn("cue.mp3",reply["content"][0]["text"])

    def test_partial_scope_denied(self):
        with self.assertRaises(ValueError):
            self.complete('tiktok',[{'access_token':'token','scope':'user.info.basic','open_id':'tt'},
                                    {'data':{'user':{'display_name':'A','open_id':'tt'}}}])

    def test_creative_one_variation_poll_and_retry_safety(self):
        from rbxpromo import creative
        self.complete("elevenlabs",[{"access_token":"secret","expires_in":1200}])
        signin.audio_settings({"music":True})
        calls=[]
        def schema(*fields):
            return {"properties":dict.fromkeys(fields+("context",),{}),"required":["context"]}
        def rpc(client,method,params):
            if method=="initialize": return {"protocolVersion":"2025-06-18"}
            if method=="notifications/initialized": return
            if method=="tools/list":
                return {"tools":[{"name":"creative_"+k,"inputSchema":v} for k,v in {
                    "get_flow_node_types":schema(),"generate_in_flow":schema("prompt","node_type","generations_count"),
                    "get_flow_run_status":schema("session_ids","flow_id")}.items()]}
            action=params["name"]
            self.assertTrue(params["arguments"]["context"])
            if action=="creative_get_flow_node_types":
                return {"structuredContent":{"nodes":[{"node_type":"music_generation","label":"Music"}]}}
            if action=="creative_generate_in_flow":
                calls.append(params["arguments"])
                return {"structuredContent":{"flow_id":"flow","session_ids":["s"]}}
            self.assertEqual(params["arguments"]["session_ids"],["s"])
            return {"structuredContent":{"all_completed":True,"content_url":"https://elevenlabsusercontent.com/result"}}
        with patch.object(creative.Creative,"rpc",rpc),patch.object(creative,"fetch_audio",return_value=b'ID3'+b'x'*400),patch.object(creative.time,"sleep"),patch('rbxpaths.plugin_enabled',return_value=True),patch('rbxpaths.WORK',str(self.folder/'work')):
            r=soundtrack.generate("music",{"prompt":"quiet","duration_seconds":7})
            self.assertTrue(Path(r["path"]).exists())
            self.assertEqual(calls[0]["node_type"],"music_generation")
            self.assertEqual(calls[0]["generations_count"],1)
            self.assertTrue(soundtrack.generate("music",{"prompt":"quiet","duration_seconds":7.0,"seed":3})["cached"])
            self.assertEqual(len(calls),1)
    def test_generated_tracks_in_originals(self):
        from test_promo_explainer import board
        from rbxpromo import explainer as ex
        with patch("rbxpaths.WORK",str(self.folder)):
            paths=[]
            for kind in ("music","sound_effect"):
                p=self.folder/"shorts"/"audio"/(kind+"-"+"a"*32+".mp3")
                p.parent.mkdir(parents=True,exist_ok=True)
                p.write_bytes(b'ID3'+b'x'*100)
                paths.append(str(p))
            b=board()
            b["audio"]={"music":paths[0],"effects":[{"path":paths[1],"start":.4}]}
            timing=ex.animatic(b)
            self.assertFalse(ex.compile_recipe(b,timing)["audio"])
            timing.update(audio="narration.wav",words=[{}])
            recipe=ex.compile_recipe(b,timing,"words.json")
            self.assertEqual(recipe["audio"]["music"],paths[0])
            self.assertEqual(recipe["audio"]["effects"][0]["path"],paths[1])
            b["audio"]["music"]="/tmp/other.mp3"
            with self.assertRaises(ex.Invalid): ex.validate_board(b)
